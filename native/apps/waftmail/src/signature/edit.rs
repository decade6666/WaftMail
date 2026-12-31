//! 签名编辑内核：在 `SignatureDocument` 上按选区执行格式命令、表格/名片/图片编辑、
//! 粘贴与撤销重做。纯 Rust，不依赖 GPUI，供编辑视图和测试直接使用。

use base64::Engine as _;

use super::clipboard::ClipboardSnapshot;
use super::parse;
use super::{
    Align, Block, Image, ImageMime, ImageSource, Inline, List, Paragraph, SignatureDocument, Table, TableCell, TextStyle,
    MAX_IMAGES, MAX_TOTAL_IMAGE_BYTES,
};

const HISTORY_LIMIT: usize = 50;
const IMAGE_ATOM: char = '\u{FFFC}';

/// 中文排版常用字号（pt）：小四 12pt、五号 10.5pt。
pub(crate) const CHINESE_FONT_SIZES: &[(&str, f32)] = &[
    ("初号", 42.0),
    ("小初", 36.0),
    ("一号", 26.0),
    ("小一", 24.0),
    ("二号", 22.0),
    ("小二", 18.0),
    ("三号", 16.0),
    ("小三", 15.0),
    ("四号", 14.0),
    ("小四", 12.0),
    ("五号", 10.5),
    ("小五", 9.0),
    ("六号", 7.5),
    ("小六", 6.5),
    ("七号", 5.5),
    ("八号", 5.0),
];

#[cfg(test)]
pub(crate) fn chinese_font_size_pt(name: &str) -> Option<f32> {
    CHINESE_FONT_SIZES.iter().find(|(n, _)| *n == name).map(|(_, pt)| *pt)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) struct SelectionState {
    pub(crate) anchor: usize,
    pub(crate) head: usize,
}

impl SelectionState {
    pub(crate) fn new(anchor: usize, head: usize) -> Self {
        SelectionState { anchor, head }
    }
    pub(crate) fn from(&self) -> usize {
        self.anchor.min(self.head)
    }
    pub(crate) fn to(&self) -> usize {
        self.anchor.max(self.head)
    }
    pub(crate) fn is_collapsed(&self) -> bool {
        self.anchor == self.head
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FormatState {
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) underline: bool,
    pub(crate) strike: bool,
    pub(crate) font_family: Option<String>,
    pub(crate) font_size_pt: Option<f32>,
    pub(crate) color: Option<String>,
    pub(crate) background: Option<String>,
    pub(crate) align: Align,
    pub(crate) bullet_list: bool,
    pub(crate) ordered_list: bool,
    pub(crate) link: Option<String>,
    pub(crate) in_table: bool,
    pub(crate) in_list: bool,
    pub(crate) at_image: bool,
    pub(crate) selection_empty: bool,
    pub(crate) selection_text: String,
    pub(crate) can_undo: bool,
    pub(crate) can_redo: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Block(usize),
    ListItem(usize),
    TableCell(usize, usize),
}

#[derive(Clone, Debug)]
struct Unit {
    path: Vec<Step>,
    text: String,
    flat_start: usize,
    list_kind: Option<bool>,
    in_table: bool,
}

#[derive(Clone)]
struct Snapshot {
    doc: SignatureDocument,
    selection: SelectionState,
    pending: Option<TextStyle>,
}

pub(crate) struct SignatureEdit {
    doc: SignatureDocument,
    selection: SelectionState,
    pending: Option<TextStyle>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    version: u64,
}

impl SignatureEdit {
    pub(crate) fn new(doc: SignatureDocument) -> Self {
        SignatureEdit { doc, selection: SelectionState::default(), pending: None, undo: Vec::new(), redo: Vec::new(), version: 0 }
    }

    pub(crate) fn document(&self) -> &SignatureDocument {
        &self.doc
    }

    pub(crate) fn set_document(&mut self, doc: SignatureDocument) {
        self.doc = doc;
        self.selection = SelectionState::default();
        self.pending = None;
        self.undo.clear();
        self.redo.clear();
        self.version = self.version.wrapping_add(1);
    }

    pub(crate) fn version(&self) -> u64 {
        self.version
    }

    pub(crate) fn unit_ranges(&self) -> Vec<(usize, usize)> {
        self.units().into_iter().map(|u| (u.flat_start, u.text.len())).collect()
    }

    pub(crate) fn html(&self) -> String {
        self.doc.html()
    }

    pub(crate) fn text(&self) -> String {
        self.doc.text()
    }

    pub(crate) fn selection(&self) -> SelectionState {
        self.selection
    }

    pub(crate) fn set_selection(&mut self, anchor: usize, head: usize) {
        let flat = self.flat_text();
        let clamp = |offset: usize| floor_char_boundary(&flat, offset.min(flat.len()));
        let next = SelectionState::new(clamp(anchor), clamp(head));
        if next != self.selection {
            self.pending = None;
        }
        self.selection = next;
    }

    pub(crate) fn select_all(&mut self) {
        let len = self.flat_text().len();
        self.selection = SelectionState::new(0, len);
        self.pending = None;
    }

    pub(crate) fn flat_text(&self) -> String {
        let units = self.units();
        units.iter().map(|u| u.text.as_str()).collect::<Vec<_>>().join("\n")
    }

    pub(crate) fn selection_text(&self) -> String {
        if self.selection.is_collapsed() {
            return String::new();
        }
        let flat = self.flat_text();
        let from = self.selection.from().min(flat.len());
        let to = self.selection.to().min(flat.len());
        if from <= to && flat.is_char_boundary(from) && flat.is_char_boundary(to) {
            flat[from..to].to_string()
        } else {
            String::new()
        }
    }

    pub(crate) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(crate) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub(crate) fn undo(&mut self) -> bool {
        let Some(snapshot) = self.undo.pop() else { return false };
        self.redo.push(self.snapshot());
        self.restore(snapshot);
        true
    }

    pub(crate) fn redo(&mut self) -> bool {
        let Some(snapshot) = self.redo.pop() else { return false };
        self.undo.push(self.snapshot());
        self.restore(snapshot);
        true
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot { doc: self.doc.clone(), selection: self.selection, pending: self.pending.clone() }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.doc = snapshot.doc;
        self.selection = snapshot.selection;
        self.pending = snapshot.pending;
        self.version = self.version.wrapping_add(1);
    }

    fn push_snapshot(&mut self, snapshot: Snapshot) {
        self.undo.push(snapshot);
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.version = self.version.wrapping_add(1);
    }

    fn ensure_editable(&mut self) {
        if self.doc.blocks.is_empty() {
            self.doc.blocks.push(Block::Paragraph(Paragraph::default()));
            self.selection = SelectionState::default();
        }
    }

    fn units(&self) -> Vec<Unit> {
        let mut out = Vec::new();
        let mut path = Vec::new();
        let mut flat = 0usize;
        collect_units(&self.doc.blocks, &mut path, None, false, &mut flat, &mut out);
        out
    }

    fn style_at_flat_in(&self, units: &[Unit], offset: usize) -> TextStyle {
        if units.is_empty() {
            return TextStyle::default();
        }
        let (ui, local) = locate(units, offset);
        let Some(p) = paragraph_ref(&self.doc.blocks, &units[ui].path) else { return TextStyle::default() };
        style_at_paragraph(p, local)
    }

    fn style_at_flat(&self, offset: usize) -> TextStyle {
        let units = self.units();
        self.style_at_flat_in(&units, offset)
    }

    pub(crate) fn format_state(&self) -> FormatState {
        let units = self.units();
        let flat_len = units.last().map(|u| u.flat_start + u.text.len()).unwrap_or(0);
        let from = self.selection.from().min(flat_len);
        let to = self.selection.to().min(flat_len);
        let collapsed = from == to;
        let (styles, align, list_kind, in_table) = if units.is_empty() {
            (Vec::new(), Align::Left, None, false)
        } else if collapsed {
            let (ui, _) = locate(&units, from);
            let style = self.pending.clone().unwrap_or_else(|| self.style_at_flat_in(&units, from));
            let unit = &units[ui];
            (vec![style], paragraph_ref(&self.doc.blocks, &unit.path).map(|p| p.align).unwrap_or(Align::Left), unit.list_kind, unit.in_table)
        } else {
            let mut styles = Vec::new();
            let mut aligns = Vec::new();
            let mut unit_list = None;
            let mut any_in_table = false;
            for unit in &units {
                let u_start = unit.flat_start;
                let u_end = u_start + unit.text.len();
                if to <= u_start || from >= u_end {
                    continue;
                }
                let local_from = from.saturating_sub(u_start).min(unit.text.len());
                let local_to = to.saturating_sub(u_start).min(unit.text.len());
                if let Some(p) = paragraph_ref(&self.doc.blocks, &unit.path) {
                    aligns.push(p.align);
                    collect_styles_in_range(p, local_from, local_to, &mut styles);
                }
                if unit_list.is_none() {
                    unit_list = unit.list_kind;
                }
                any_in_table |= unit.in_table;
            }
            let align = aligns.first().copied().filter(|a| aligns.iter().all(|x| x == a)).unwrap_or(Align::Left);
            (styles, align, unit_list, any_in_table)
        };
        let default_style = TextStyle::default();
        let first = styles.first().unwrap_or(&default_style);
        let all_flag = |f: fn(&TextStyle) -> bool| !styles.is_empty() && styles.iter().all(f);
        let common_str = |get: fn(&TextStyle) -> Option<String>| -> Option<String> {
            let first = first.clone();
            let first_val = get(&first);
            styles.iter().all(|s| get(s) == first_val).then_some(first_val).flatten()
        };
        let common_size = || -> Option<f32> {
            let first_val = first.font_size_pt;
            styles.iter().all(|s| s.font_size_pt == first_val).then_some(first_val).flatten()
        };
        let (bullet_list, ordered_list, in_list) = if collapsed {
            (list_kind == Some(false), list_kind == Some(true), list_kind.is_some())
        } else {
            let ordered = !styles.is_empty() && list_kind == Some(true);
            let bullet = !styles.is_empty() && list_kind == Some(false);
            (bullet, ordered, list_kind.is_some())
        };
        FormatState {
            bold: all_flag(|s| s.bold),
            italic: all_flag(|s| s.italic),
            underline: all_flag(|s| s.underline),
            strike: all_flag(|s| s.strike),
            font_family: common_str(|s| s.font_family.clone()),
            font_size_pt: common_size(),
            color: common_str(|s| s.color.clone()),
            background: common_str(|s| s.background.clone()),
            align,
            bullet_list,
            ordered_list,
            link: common_str(|s| s.link.clone()),
            in_table,
            in_list,
            at_image: self.image_target().is_some(),
            selection_empty: collapsed,
            selection_text: self.selection_text(),
            can_undo: self.can_undo(),
            can_redo: self.can_redo(),
        }
    }

    // -----------------------------------------------------------------------------------------
    // Text input and history

    pub(crate) fn insert_text(&mut self, text: &str) -> bool {
        self.replace_selection_with_text(text)
    }

    fn replace_selection_with_text(&mut self, text: &str) -> bool {
        let from = self.selection.from();
        let to = self.selection.to();
        if text.is_empty() && from == to {
            return false;
        }
        let style = self.pending.clone().unwrap_or_else(|| self.style_at_flat(from));
        self.replace_range_with_style(from, to, text, &style)
    }

    pub(crate) fn replace_range(&mut self, from: usize, to: usize, text: &str) -> bool {
        let flat = self.flat_text();
        let clamp = |offset: usize| floor_char_boundary(&flat, offset.min(flat.len()));
        let (from, to) = (clamp(from), clamp(to));
        let (from, to) = (from.min(to), from.max(to));
        if text.is_empty() && from == to {
            return false;
        }
        let style = self.pending.clone().unwrap_or_else(|| self.style_at_flat(from));
        self.replace_range_with_style(from, to, text, &style)
    }

    fn replace_range_with_style(&mut self, from: usize, to: usize, text: &str, style: &TextStyle) -> bool {
        let snapshot = self.snapshot();
        self.ensure_editable();
        let flat = self.flat_text();
        let (from, to) = (from.min(flat.len()), to.min(flat.len()));
        let (from, to) = (from.min(to), from.max(to));
        let caret = if from != to { self.delete_range_impl(from, to) } else { from };
        let caret = self.insert_text_at_impl(caret, text, style);
        self.selection = SelectionState::new(caret, caret);
        self.pending = None;
        self.push_snapshot(snapshot);
        true
    }

    pub(crate) fn backspace(&mut self) -> bool {
        if !self.selection.is_collapsed() {
            return self.replace_selection_with_text("");
        }
        let flat = self.flat_text();
        let caret = self.selection.from().min(flat.len());
        if caret == 0 {
            return false;
        }
        let mut prev = caret - 1;
        while prev > 0 && !flat.is_char_boundary(prev) {
            prev -= 1;
        }
        self.replace_range(prev, caret, "")
    }

    pub(crate) fn delete_forward(&mut self) -> bool {
        if !self.selection.is_collapsed() {
            return self.replace_selection_with_text("");
        }
        let flat = self.flat_text();
        let caret = self.selection.from().min(flat.len());
        if caret >= flat.len() {
            return false;
        }
        let mut next = caret + 1;
        while next < flat.len() && !flat.is_char_boundary(next) {
            next += 1;
        }
        self.replace_range(caret, next, "")
    }

    fn delete_range_impl(&mut self, from: usize, to: usize) -> usize {
        let units = self.units();
        if units.is_empty() {
            return 0;
        }
        let total_len = units.last().map(|u| u.flat_start + u.text.len()).unwrap_or(0);
        if from == 0 && to >= total_len {
            self.doc.blocks.clear();
            self.doc.blocks.push(Block::Paragraph(Paragraph::default()));
            return 0;
        }
        let (su, so) = locate(&units, from);
        let (eu, eo) = locate(&units, to);
        if su == eu {
            if so != eo {
                let path = units[su].path.clone();
                if let Some(p) = paragraph_mut(&mut self.doc.blocks, &path) {
                    delete_in_paragraph(p, so, eo);
                }
            }
            return units[su].flat_start + so;
        }
        let start_offset = units[su].flat_start + so;
        let paths: Vec<Vec<Step>> = units.iter().map(|u| u.path.clone()).collect();
        if let Some(p) = paragraph_mut(&mut self.doc.blocks, &paths[su]) {
            delete_in_paragraph(p, so, units[su].text.len());
        }
        for i in su + 1..eu {
            if let Some(p) = paragraph_mut(&mut self.doc.blocks, &paths[i]) {
                delete_in_paragraph(p, 0, units[i].text.len());
            }
        }
        if let Some(p) = paragraph_mut(&mut self.doc.blocks, &paths[eu]) {
            delete_in_paragraph(p, 0, eo);
        }
        let start_block = match paths[su].as_slice() {
            [Step::Block(i)] => Some(*i),
            _ => None,
        };
        let end_block = match paths[eu].as_slice() {
            [Step::Block(i)] => Some(*i),
            _ => None,
        };
        if let (Some(sb), Some(eb)) = (start_block, end_block) {
            if sb < eb && (sb..=eb).all(|i| matches!(self.doc.blocks.get(i), Some(Block::Paragraph(_)))) {
                let end_inlines: Vec<Inline> = match self.doc.blocks.get(eb) {
                    Some(Block::Paragraph(p)) => p
                        .inlines
                        .iter()
                        .filter(|inline| !matches!(inline, Inline::ParagraphProps(_)))
                        .cloned()
                        .collect(),
                    _ => Vec::new(),
                };
                if let Some(Block::Paragraph(p)) = self.doc.blocks.get_mut(sb) {
                    p.inlines.extend(end_inlines);
                    p.inlines = merge_inlines(std::mem::take(&mut p.inlines));
                }
                self.doc.blocks.drain(sb + 1..=eb);
            }
        }
        start_offset
    }

    fn insert_text_at_impl(&mut self, offset: usize, text: &str, style: &TextStyle) -> usize {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut lines = normalized.split('\n');
        let first = lines.next().unwrap_or("");
        let mut caret = self.insert_single_line(offset, first, style);
        for line in lines {
            let units = self.units();
            if units.is_empty() {
                break;
            }
            let (ui, local) = locate(&units, caret);
            let path = units[ui].path.clone();
            let parent_path = path[..path.len().saturating_sub(1)].to_vec();
            let block_idx = match path.last() {
                Some(Step::Block(i)) => *i,
                _ => 0,
            };
            let (align, left, right) = match paragraph_mut(&mut self.doc.blocks, &path) {
                Some(p) => {
                    let (left, right) = split_inlines(std::mem::take(&mut p.inlines), local);
                    (p.align, merge_inlines(left), merge_inlines(right))
                }
                None => break,
            };
            if let Some(p) = paragraph_mut(&mut self.doc.blocks, &path) {
                p.inlines = left;
            }
            let new_block = Block::Paragraph(Paragraph { align, inlines: right });
            if let Some(container) = container_mut(&mut self.doc.blocks, &parent_path) {
                let insert_at = (block_idx + 1).min(container.len());
                container.insert(insert_at, new_block);
            } else {
                break;
            }
            let mut new_path = parent_path;
            new_path.push(Step::Block(block_idx + 1));
            let new_units = self.units();
            let new_ui = new_units.iter().position(|u| u.path == new_path).unwrap_or(ui);
            let start = new_units.get(new_ui).map(|u| u.flat_start).unwrap_or(0);
            caret = self.insert_single_line(start, line, style);
        }
        caret
    }

    fn insert_single_line(&mut self, offset: usize, line: &str, style: &TextStyle) -> usize {
        let units = self.units();
        if units.is_empty() {
            return 0;
        }
        let (ui, local) = locate(&units, offset);
        let path = units[ui].path.clone();
        let flat_start = units[ui].flat_start;
        if let Some(p) = paragraph_mut(&mut self.doc.blocks, &path) {
            let (left, right) = split_inlines(std::mem::take(&mut p.inlines), local);
            let mut inlines = left;
            if !line.is_empty() {
                inlines.push(Inline::Text { text: line.to_string(), style: style.clone() });
            }
            inlines.extend(right);
            p.inlines = merge_inlines(inlines);
        }
        flat_start + local + line.len()
    }

    // -----------------------------------------------------------------------------------------
    // Style commands

    fn apply_style(&mut self, f: impl Fn(&mut TextStyle) -> bool) -> bool {
        let from = self.selection.from();
        let to = self.selection.to();
        let snapshot = self.snapshot();
        let changed = self.apply_style_range(from, to, f);
        if changed {
            self.push_snapshot(snapshot);
        }
        changed
    }

    fn apply_style_range(&mut self, from: usize, to: usize, f: impl Fn(&mut TextStyle) -> bool) -> bool {
        if from == to {
            let mut style = self.pending.clone().unwrap_or_else(|| self.style_at_flat(from));
            if f(&mut style) {
                self.pending = Some(style);
                return true;
            }
            return false;
        }
        let units = self.units();
        let mut changed = false;
        for unit in &units {
            let u_start = unit.flat_start;
            let u_end = u_start + unit.text.len();
            if to <= u_start || from >= u_end {
                continue;
            }
            let local_from = from.saturating_sub(u_start).min(unit.text.len());
            let local_to = to.saturating_sub(u_start).min(unit.text.len());
            if local_from >= local_to {
                continue;
            }
            if let Some(p) = paragraph_mut(&mut self.doc.blocks, &unit.path) {
                if modify_style_range(p, local_from, local_to, &f) {
                    changed = true;
                }
            }
        }
        changed
    }

    fn toggle_style(&mut self, active: bool, f: impl Fn(&mut TextStyle, bool) -> bool) -> bool {
        let set = !active;
        self.apply_style(|style| f(style, set))
    }

    pub(crate) fn toggle_bold(&mut self) -> bool {
        let active = self.format_state().bold;
        self.toggle_style(active, |s, v| {
            if s.bold == v { false } else { s.bold = v; true }
        })
    }

    pub(crate) fn toggle_italic(&mut self) -> bool {
        let active = self.format_state().italic;
        self.toggle_style(active, |s, v| {
            if s.italic == v { false } else { s.italic = v; true }
        })
    }

    pub(crate) fn toggle_underline(&mut self) -> bool {
        let active = self.format_state().underline;
        self.toggle_style(active, |s, v| {
            if s.underline == v { false } else { s.underline = v; true }
        })
    }

    pub(crate) fn toggle_strike(&mut self) -> bool {
        let active = self.format_state().strike;
        self.toggle_style(active, |s, v| {
            if s.strike == v { false } else { s.strike = v; true }
        })
    }

    pub(crate) fn set_font_family(&mut self, family: Option<&str>) -> Result<(), String> {
        let value = match family {
            Some(raw) => Some(parse::sanitize_font_family(raw).ok_or_else(|| "字体名称无效".to_string())?),
            None => None,
        };
        self.apply_style(|s| {
            if s.font_family == value {
                false
            } else {
                s.font_family = value.clone();
                true
            }
        });
        Ok(())
    }

    pub(crate) fn set_font_size_pt(&mut self, size: Option<f32>) -> Result<(), String> {
        let value = match size {
            Some(pt) => {
                if !pt.is_finite() || !(4.0..=200.0).contains(&pt) {
                    return Err("字号超出范围".into());
                }
                Some(((pt * 100.0).round() / 100.0) as f32)
            }
            None => None,
        };
        self.apply_style(|s| {
            if s.font_size_pt == value {
                false
            } else {
                s.font_size_pt = value;
                true
            }
        });
        Ok(())
    }

    pub(crate) fn set_text_color(&mut self, color: Option<&str>) -> Result<(), String> {
        let value = match color {
            Some(raw) => Some(parse::sanitize_color(raw).ok_or_else(|| "颜色值无效".to_string())?),
            None => None,
        };
        self.apply_style(|s| {
            if s.color == value {
                false
            } else {
                s.color = value.clone();
                true
            }
        });
        Ok(())
    }

    pub(crate) fn set_background_color(&mut self, color: Option<&str>) -> Result<(), String> {
        let value = match color {
            Some(raw) => Some(parse::sanitize_color(raw).ok_or_else(|| "颜色值无效".to_string())?),
            None => None,
        };
        self.apply_style(|s| {
            if s.background == value {
                false
            } else {
                s.background = value.clone();
                true
            }
        });
        Ok(())
    }

    pub(crate) fn set_link(&mut self, href: &str) -> Result<(), String> {
        let href = parse::safe_href(href).ok_or_else(|| "签名链接只允许 http、https、mailto 或 tel".to_string())?;
        self.apply_style(|s| {
            if s.link.as_deref() == Some(href.as_str()) {
                false
            } else {
                s.link = Some(href.clone());
                true
            }
        });
        Ok(())
    }

    pub(crate) fn remove_link(&mut self) -> bool {
        self.apply_style(|s| {
            if s.link.is_none() {
                false
            } else {
                s.link = None;
                true
            }
        })
    }

    pub(crate) fn clear_formatting(&mut self) -> bool {
        let from = self.selection.from();
        let to = self.selection.to();
        let snapshot = self.snapshot();
        let mut changed = false;
        if from == to {
            if self.pending.take().is_some() {
                changed = true;
            }
            self.pending = Some(TextStyle::default());
        } else {
            changed |= self.apply_style_range(from, to, |s| {
                if *s == TextStyle::default() {
                    false
                } else {
                    *s = TextStyle::default();
                    true
                }
            });
            let units = self.units();
            for unit in &units {
                let u_start = unit.flat_start;
                let u_end = u_start + unit.text.len();
                if to <= u_start || from >= u_end {
                    continue;
                }
                if let Some(p) = paragraph_mut(&mut self.doc.blocks, &unit.path) {
                    if p.align != Align::Left {
                        p.align = Align::Left;
                        changed = true;
                    }
                }
            }
        }
        if changed {
            self.push_snapshot(snapshot);
        }
        changed
    }

    pub(crate) fn set_alignment(&mut self, align: Align) -> bool {
        let from = self.selection.from();
        let to = self.selection.to();
        let snapshot = self.snapshot();
        let units = self.units();
        if units.is_empty() {
            self.doc.blocks.push(Block::Paragraph(Paragraph { align, inlines: Vec::new() }));
            self.selection = SelectionState::default();
            self.push_snapshot(snapshot);
            return true;
        }
        let mut changed = false;
        for unit in &units {
            let u_start = unit.flat_start;
            let u_end = u_start + unit.text.len();
            let hit = if from == to { from >= u_start && from <= u_end } else { !(to <= u_start || from >= u_end) };
            if !hit {
                continue;
            }
            if let Some(p) = paragraph_mut(&mut self.doc.blocks, &unit.path) {
                if p.align != align {
                    p.align = align;
                    changed = true;
                }
            }
        }
        if changed {
            self.push_snapshot(snapshot);
        }
        changed
    }

    // -----------------------------------------------------------------------------------------
    // Lists and tables

    pub(crate) fn toggle_bullet_list(&mut self) -> bool {
        self.toggle_list(false)
    }

    pub(crate) fn toggle_ordered_list(&mut self) -> bool {
        self.toggle_list(true)
    }

    fn toggle_list(&mut self, ordered: bool) -> bool {
        if self.doc.blocks.is_empty() {
            self.ensure_editable();
        }
        let units = self.units();
        if units.is_empty() {
            return false;
        }
        let (ui, _) = locate(&units, self.selection.from());
        let Some(Step::Block(top)) = units[ui].path.first().copied() else { return false };
        let snapshot = self.snapshot();
        let Some(current) = self.doc.blocks.get(top).cloned() else { return false };
        let mut changed = false;
        match current {
            Block::Paragraph(paragraph) => {
                self.doc.blocks[top] = Block::List(List { ordered, start: 1, items: vec![vec![Block::Paragraph(paragraph)]] });
                changed = true;
            }
            Block::List(mut list) => {
                if list.ordered == ordered {
                    let replacement: Vec<Block> = list.items.into_iter().flatten().collect();
                    self.doc.blocks.splice(top..=top, replacement);
                } else {
                    list.ordered = ordered;
                    list.start = 1;
                    self.doc.blocks[top] = Block::List(list);
                }
                changed = true;
            }
            Block::Table(_) => {}
        }
        if changed {
            self.pending = None;
            let flat = self.flat_text();
            let clamp = |offset: usize| floor_char_boundary(&flat, offset.min(flat.len()));
            self.selection = SelectionState::new(clamp(self.selection.anchor), clamp(self.selection.head));
            self.push_snapshot(snapshot);
        }
        changed
    }

    fn top_block_at_selection(&self) -> Option<usize> {
        let units = self.units();
        if units.is_empty() {
            return None;
        }
        let (ui, _) = locate(&units, self.selection.from());
        match units[ui].path.first() {
            Some(Step::Block(i)) => Some(*i),
            _ => None,
        }
    }

    pub(crate) fn insert_table(&mut self, rows: usize, cols: usize) -> Result<(), String> {
        if rows == 0 || rows > 20 || cols == 0 || cols > 8 {
            return Err("表格行列数超出范围".into());
        }
        let snapshot = self.snapshot();
        let insert_at = self.top_block_at_selection().map(|i| i + 1).unwrap_or(0);
        let table = Table {
            rows: (0..rows)
                .map(|_| {
                    (0..cols)
                        .map(|_| TableCell { blocks: vec![Block::Paragraph(Paragraph::default())], ..Default::default() })
                        .collect()
                })
                .collect(),
            ..Default::default()
        };
        self.doc.blocks.insert(insert_at.min(self.doc.blocks.len()), Block::Table(table));
        let path = vec![Step::Block(insert_at), Step::TableCell(0, 0), Step::Block(0)];
        let units = self.units();
        let start = units.iter().find(|u| u.path == path).map(|u| u.flat_start).unwrap_or(0);
        self.selection = SelectionState::new(start, start);
        self.pending = None;
        self.push_snapshot(snapshot);
        Ok(())
    }

    /// 移除光标所在的最内层表格；嵌套在单元格里的内层表格只删自己，保留外层和其余内容。
    pub(crate) fn remove_table(&mut self) -> bool {
        let units = self.units();
        let Some(unit) = units.get(locate(&units, self.selection.from()).0) else { return false };
        let path = unit.path.clone();
        let target = match path.iter().rposition(|step| matches!(step, Step::TableCell(_, _))) {
            Some(cell_index) if cell_index > 0 => match path[cell_index - 1] {
                Step::Block(index) => Some((path[..cell_index - 1].to_vec(), index)),
                _ => None,
            },
            Some(_) => None,
            None => match path.first() {
                Some(Step::Block(index)) if matches!(self.doc.blocks.get(*index), Some(Block::Table(_))) => {
                    Some((Vec::new(), *index))
                }
                _ => None,
            },
        };
        let Some((container_path, index)) = target else { return false };
        let snapshot = self.snapshot();
        let Some(container) = container_mut(&mut self.doc.blocks, &container_path) else { return false };
        if !matches!(container.get(index), Some(Block::Table(_))) {
            return false;
        }
        container.remove(index);
        let flat = self.flat_text();
        let clamp = |offset: usize| floor_char_boundary(&flat, offset.min(flat.len()));
        self.selection = SelectionState::new(clamp(self.selection.anchor), clamp(self.selection.head));
        self.pending = None;
        self.push_snapshot(snapshot);
        true
    }

    // -----------------------------------------------------------------------------------------
    // Card

    pub(crate) fn insert_card(&mut self, name: &str, email: &str) -> Result<(), String> {
        let name = sanitize_card_name(name)?;
        let email = validate_card_email(email)?;
        let snapshot = self.snapshot();
        let insert_at = self.top_block_at_selection().map(|i| i + 1).unwrap_or(0).min(self.doc.blocks.len());
        let name_para = Paragraph {
            align: Align::Left,
            inlines: vec![Inline::Text { text: name, style: TextStyle { bold: true, ..Default::default() } }],
        };
        let email_para = Paragraph {
            align: Align::Left,
            inlines: vec![Inline::Text {
                text: email.clone(),
                style: TextStyle { link: Some(format!("mailto:{email}")), ..Default::default() },
            }],
        };
        self.doc.blocks.insert(insert_at, Block::Paragraph(name_para));
        self.doc.blocks.insert(insert_at + 1, Block::Paragraph(email_para));
        let path = vec![Step::Block(insert_at + 1)];
        let units = self.units();
        let caret = units.iter().find(|u| u.path == path).map(|u| u.flat_start + u.text.len()).unwrap_or(0);
        self.selection = SelectionState::new(caret, caret);
        self.pending = None;
        self.push_snapshot(snapshot);
        Ok(())
    }

    // -----------------------------------------------------------------------------------------
    // Images

    pub(crate) fn has_missing_image(&self) -> bool {
        count_missing_images(&self.doc.blocks) > 0
    }

    /// Selects the first missing image placeholder so the host can replace it.
    pub(crate) fn select_first_missing_image(&mut self) -> bool {
        let units = self.units();
        for unit in &units {
            let Some(p) = paragraph_ref(&self.doc.blocks, &unit.path) else { continue };
            let mut pos = 0usize;
            for inline in &p.inlines {
                if matches!(inline, Inline::Image(Image { source: ImageSource::Missing, .. })) {
                    let offset = unit.flat_start + pos;
                    self.selection = SelectionState::new(offset, offset);
                    self.pending = None;
                    return true;
                }
                pos += inline_flat_len(inline);
            }
        }
        false
    }

    fn image_target(&self) -> Option<(Vec<Step>, usize)> {
        let units = self.units();
        if units.is_empty() {
            return None;
        }
        let from = self.selection.from();
        let to = self.selection.to();
        for unit in &units {
            let u_start = unit.flat_start;
            let u_end = u_start + unit.text.len();
            if from == to {
                if from < u_start || from > u_end {
                    continue;
                }
            } else if to <= u_start || from >= u_end {
                continue;
            }
            let local_from = from.saturating_sub(u_start).min(unit.text.len());
            let local_to = to.saturating_sub(u_start).min(unit.text.len());
            let Some(p) = paragraph_ref(&self.doc.blocks, &unit.path) else { continue };
            if let Some(idx) = find_image_index(p, local_from, local_to, from == to) {
                return Some((unit.path.clone(), idx));
            }
        }
        None
    }

    fn image_counts(&self) -> (usize, usize) {
        fn walk(blocks: &[Block], count: &mut usize, bytes: &mut usize) {
            for block in blocks {
                match block {
                    Block::Paragraph(p) => {
                        for inline in &p.inlines {
                            if let Inline::Image(Image { source: ImageSource::Data { bytes_len, .. }, .. }) = inline {
                                *count += 1;
                                *bytes += *bytes_len;
                            }
                        }
                    }
                    Block::List(l) => {
                        for item in &l.items {
                            walk(item, count, bytes);
                        }
                    }
                    Block::Table(t) => {
                        for row in &t.rows {
                            for cell in row {
                                walk(&cell.blocks, count, bytes);
                            }
                        }
                    }
                }
            }
        }
        let (mut count, mut bytes) = (0, 0);
        walk(&self.doc.blocks, &mut count, &mut bytes);
        (count, bytes)
    }

    fn validated_image(bytes: &[u8]) -> Result<(ImageMime, u32, u32), String> {
        let (mime_type, width, height) = waftmail_core::AccountProfile::validate_signature_image(bytes)?;
        let mime = match mime_type {
            "image/png" => ImageMime::Png,
            "image/jpeg" => ImageMime::Jpeg,
            _ => return Err("签名图片必须是 PNG 或 JPEG".into()),
        };
        Ok((mime, width, height))
    }

    pub(crate) fn insert_image_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        let (mime, width, height) = Self::validated_image(bytes)?;
        let (count, total) = self.image_counts();
        if count >= MAX_IMAGES {
            return Err(format!("签名最多包含 {MAX_IMAGES} 张图片"));
        }
        if total + bytes.len() > MAX_TOTAL_IMAGE_BYTES {
            return Err(format!("签名图片总大小超过 {} MiB 上限", MAX_TOTAL_IMAGE_BYTES / (1024 * 1024)));
        }
        let snapshot = self.snapshot();
        self.ensure_editable();
        let from = self.selection.from();
        let to = self.selection.to();
        let caret = if from != to { self.delete_range_impl(from, to) } else { from };
        let units = self.units();
        let (ui, local) = locate(&units, caret);
        let path = units[ui].path.clone();
        let flat_start = units[ui].flat_start;
        let image = Inline::Image(Image {
            source: ImageSource::Data {
                mime,
                base64: base64::engine::general_purpose::STANDARD.encode(bytes),
                bytes_len: bytes.len(),
            },
            alt: None,
            width: Some(width),
            height: Some(height),
        });
        if let Some(p) = paragraph_mut(&mut self.doc.blocks, &path) {
            let (left, right) = split_inlines(std::mem::take(&mut p.inlines), local);
            let mut inlines = left;
            inlines.push(image);
            inlines.extend(right);
            p.inlines = merge_inlines(inlines);
        }
        let after = flat_start + local + IMAGE_ATOM.len_utf8();
        self.selection = SelectionState::new(after, after);
        self.pending = None;
        self.push_snapshot(snapshot);
        Ok(())
    }

    pub(crate) fn replace_image_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        let (mime, width, height) = Self::validated_image(bytes)?;
        let (path, idx) = self.image_target().ok_or_else(|| "没有选中的签名图片".to_string())?;
        let (count, total) = self.image_counts();
        let existing = paragraph_ref(&self.doc.blocks, &path)
            .and_then(|p| p.inlines.get(idx))
            .and_then(|inline| match inline {
                Inline::Image(Image { source: ImageSource::Data { bytes_len, .. }, .. }) => Some(*bytes_len),
                _ => None,
            });
        let new_count = if existing.is_some() { count } else { count + 1 };
        let new_total = total - existing.unwrap_or(0) + bytes.len();
        if new_count > MAX_IMAGES {
            return Err(format!("签名最多包含 {MAX_IMAGES} 张图片"));
        }
        if new_total > MAX_TOTAL_IMAGE_BYTES {
            return Err(format!("签名图片总大小超过 {} MiB 上限", MAX_TOTAL_IMAGE_BYTES / (1024 * 1024)));
        }
        let snapshot = self.snapshot();
        let Some(p) = paragraph_mut(&mut self.doc.blocks, &path) else { return Err("没有选中的签名图片".into()) };
        let Some(Inline::Image(img)) = p.inlines.get_mut(idx) else { return Err("没有选中的签名图片".into()) };
        img.source = ImageSource::Data {
            mime,
            base64: base64::engine::general_purpose::STANDARD.encode(bytes),
            bytes_len: bytes.len(),
        };
        if img.width.is_none() {
            img.width = Some(width);
        }
        if img.height.is_none() {
            img.height = Some(height);
        }
        self.pending = None;
        self.push_snapshot(snapshot);
        Ok(())
    }

    pub(crate) fn remove_image(&mut self) -> bool {
        let Some((path, idx)) = self.image_target() else { return false };
        let snapshot = self.snapshot();
        let Some(p) = paragraph_mut(&mut self.doc.blocks, &path) else { return false };
        if idx >= p.inlines.len() {
            return false;
        }
        p.inlines.remove(idx);
        p.inlines = merge_inlines(std::mem::take(&mut p.inlines));
        let flat = self.flat_text();
        let clamp = |offset: usize| floor_char_boundary(&flat, offset.min(flat.len()));
        self.selection = SelectionState::new(clamp(self.selection.anchor), clamp(self.selection.head));
        self.pending = None;
        self.push_snapshot(snapshot);
        true
    }

    fn image_aspect(&self, path: &[Step], idx: usize) -> Option<(u32, u32)> {
        let p = paragraph_ref(&self.doc.blocks, path)?;
        let Inline::Image(img) = p.inlines.get(idx)? else { return None };
        match &img.source {
            ImageSource::Data { base64, .. } => {
                let bytes = base64::engine::general_purpose::STANDARD.decode(base64).ok()?;
                let (_, w, h) = Self::validated_image(&bytes).ok()?;
                Some((w, h))
            }
            ImageSource::Missing => img.width.zip(img.height),
        }
    }

    pub(crate) fn resize_image(&mut self, width: Option<u32>, height: Option<u32>) -> Result<(), String> {
        let (path, idx) = self.image_target().ok_or_else(|| "没有选中的签名图片".to_string())?;
        let (intrinsic_w, intrinsic_h) = self.image_aspect(&path, idx).unwrap_or((1, 1));
        let (intrinsic_w, intrinsic_h) = (intrinsic_w.max(1), intrinsic_h.max(1));
        let (new_w, new_h) = match (width, height) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, ((u64::from(w) * u64::from(intrinsic_h) + u64::from(intrinsic_w) / 2) / u64::from(intrinsic_w)).max(1) as u32),
            (None, Some(h)) => (((u64::from(h) * u64::from(intrinsic_w) + u64::from(intrinsic_h) / 2) / u64::from(intrinsic_h)).max(1) as u32, h),
            (None, None) => return Err("图片尺寸无效".into()),
        };
        if new_w == 0 || new_w > 10_000 || new_h == 0 || new_h > 10_000 {
            return Err("图片尺寸无效".into());
        }
        let snapshot = self.snapshot();
        let Some(p) = paragraph_mut(&mut self.doc.blocks, &path) else { return Err("没有选中的签名图片".into()) };
        let Some(Inline::Image(img)) = p.inlines.get_mut(idx) else { return Err("没有选中的签名图片".into()) };
        img.width = Some(new_w);
        img.height = Some(new_h);
        self.pending = None;
        self.push_snapshot(snapshot);
        Ok(())
    }

    pub(crate) fn scale_image_to_width(&mut self, width: u32) -> Result<(), String> {
        if width == 0 || width > 10_000 {
            return Err("图片尺寸无效".into());
        }
        let (path, idx) = self.image_target().ok_or_else(|| "没有选中的签名图片".to_string())?;
        let current = paragraph_ref(&self.doc.blocks, &path).and_then(|p| match p.inlines.get(idx) {
            Some(Inline::Image(img)) => img.width.zip(img.height),
            _ => None,
        });
        let (src_w, src_h) = current.or_else(|| self.image_aspect(&path, idx)).unwrap_or((1, 1));
        let height = ((u64::from(width) * u64::from(src_h.max(1)) + u64::from(src_w.max(1)) / 2) / u64::from(src_w.max(1))).max(1) as u32;
        self.resize_image(Some(width), Some(height))
    }

    // -----------------------------------------------------------------------------------------
    // Paste

    pub(crate) fn paste_plain(&mut self, text: &str) -> bool {
        let doc = SignatureDocument::from_plain(text);
        self.paste_document(&doc)
    }

    pub(crate) fn paste_snapshot(&mut self, snapshot: &ClipboardSnapshot) -> Result<bool, String> {
        let Some(doc) = super::clipboard::resolve_paste(snapshot)? else { return Ok(false) };
        self.paste_checked(&doc)
    }

    pub(crate) fn paste_html_source(&mut self, html: &str) -> Result<bool, String> {
        let html = waftmail_rich_text::cf_html::normalize_table_fragment(html.trim_start_matches('\u{feff}').to_owned());
        let doc = SignatureDocument::from_html(&html)?;
        self.paste_checked(&doc)
    }

    fn paste_checked(&mut self, doc: &SignatureDocument) -> Result<bool, String> {
        if doc.blocks.is_empty() {
            return Ok(false);
        }
        if !self.paste_document(doc) {
            return Err("粘贴后签名超出大小、层级或图片数量限制".into());
        }
        Ok(true)
    }

    pub(crate) fn paste_document(&mut self, pasted: &SignatureDocument) -> bool {
        if pasted.blocks.is_empty() {
            return false;
        }
        // Work on a candidate: a rejected paste must not affect redo or the selection.
        let mut candidate = Self::new(self.doc.clone());
        candidate.selection = self.selection;
        if !candidate.splice_paste(pasted) {
            return false;
        }
        let (count, total) = candidate.image_counts();
        if count > MAX_IMAGES || total > MAX_TOTAL_IMAGE_BYTES
            || SignatureDocument::from_html(&candidate.html()).is_err() {
            return false;
        }
        self.push_snapshot(self.snapshot());
        self.doc = candidate.doc;
        self.selection = candidate.selection;
        self.pending = None;
        true
    }

    fn splice_paste(&mut self, pasted: &SignatureDocument) -> bool {
        let from = self.selection.from();
        let to = self.selection.to();
        if self.doc.blocks.is_empty() || (from == 0 && to > 0 && to == self.flat_text().len()) {
            self.doc = pasted.clone();
            let end = self.flat_text().len();
            self.selection = SelectionState::new(end, end);
            return true;
        }
        let caret = if from != to { self.delete_range_impl(from, to) } else { from };
        let units = self.units();
        let (ui, local) = locate(&units, caret);
        let Some(unit) = units.get(ui) else { return false };
        let Some((Step::Block(index), parent)) = unit.path.split_last() else { return false };
        let Some(container) = container_mut(&mut self.doc.blocks, parent) else { return false };
        let Some(Block::Paragraph(original)) = container.get_mut(*index) else { return false };
        let (left, right) = split_inlines(std::mem::take(&mut original.inlines), local);
        let mut blocks = pasted.blocks.clone();
        if let Some(Block::Paragraph(first)) = blocks.first_mut() {
            if !left.is_empty() || !right.is_empty() {
                first.align = original.align;
            }
            first.inlines = merge_inlines(left.into_iter().chain(std::mem::take(&mut first.inlines)).collect());
        } else if !left.is_empty() {
            blocks.insert(0, Block::Paragraph(Paragraph { align: original.align, inlines: left }));
        }
        let right_len = unit.text.len() - local;
        let mut suffix_len = right_len;
        if let Some(Block::Paragraph(last)) = blocks.last_mut() {
            last.inlines.extend(right);
            last.inlines = merge_inlines(std::mem::take(&mut last.inlines));
        } else if !right.is_empty() {
            blocks.push(Block::Paragraph(Paragraph { align: original.align, inlines: right }));
            suffix_len += 1;
        }
        let mut inserted = Vec::new();
        collect_units(&blocks, &mut Vec::new(), None, false, &mut 0, &mut inserted);
        let Some(last) = inserted.last() else { return false };
        let end = unit.flat_start + (last.flat_start + last.text.len()).saturating_sub(suffix_len);
        container.splice(*index..=*index, blocks);
        self.selection = SelectionState::new(end, end);
        true
    }
}

// ---------------------------------------------------------------------------------------------
// Free helpers

fn floor_char_boundary(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn collect_units(blocks: &[Block], path: &mut Vec<Step>, list_kind: Option<bool>, in_table: bool, flat: &mut usize, out: &mut Vec<Unit>) {
    for (i, block) in blocks.iter().enumerate() {
        path.push(Step::Block(i));
        match block {
            Block::Paragraph(p) => {
                let text = paragraph_flat(p);
                out.push(Unit { path: path.clone(), text: text.clone(), flat_start: *flat, list_kind, in_table });
                *flat += text.len() + 1;
            }
            Block::List(list) => {
                for (item_i, item) in list.items.iter().enumerate() {
                    path.push(Step::ListItem(item_i));
                    collect_units(item, path, Some(list.ordered), in_table, flat, out);
                    path.pop();
                }
            }
            Block::Table(table) => {
                for (r, row) in table.rows.iter().enumerate() {
                    for (c, cell) in row.iter().enumerate() {
                        path.push(Step::TableCell(r, c));
                        collect_units(&cell.blocks, path, list_kind, true, flat, out);
                        path.pop();
                    }
                }
            }
        }
        path.pop();
    }
}

fn locate(units: &[Unit], offset: usize) -> (usize, usize) {
    if units.is_empty() {
        return (0, 0);
    }
    for (i, unit) in units.iter().enumerate() {
        let end = unit.flat_start + unit.text.len();
        if offset <= end {
            let local = offset.saturating_sub(unit.flat_start).min(unit.text.len());
            return (i, floor_char_boundary(&unit.text, local));
        }
    }
    let last = units.len() - 1;
    (last, units[last].text.len())
}

fn container_mut<'a>(blocks: &'a mut Vec<Block>, path: &[Step]) -> Option<&'a mut Vec<Block>> {
    let Some((first, rest)) = path.split_first() else { return Some(blocks) };
    let Step::Block(i) = first else { return None };
    let block = blocks.get_mut(*i)?;
    match rest.split_first() {
        Some((Step::ListItem(item), tail)) => {
            let Block::List(list) = block else { return None };
            let item_blocks = list.items.get_mut(*item)?;
            container_mut(item_blocks, tail)
        }
        Some((Step::TableCell(row, col), tail)) => {
            let Block::Table(table) = block else { return None };
            let cell = table.rows.get_mut(*row)?.get_mut(*col)?;
            container_mut(&mut cell.blocks, tail)
        }
        _ => None,
    }
}

fn container_ref<'a>(blocks: &'a [Block], path: &[Step]) -> Option<&'a [Block]> {
    let Some((first, rest)) = path.split_first() else { return Some(blocks) };
    let Step::Block(i) = first else { return None };
    let block = blocks.get(*i)?;
    match rest.split_first() {
        Some((Step::ListItem(item), tail)) => {
            let Block::List(list) = block else { return None };
            let item_blocks = list.items.get(*item)?;
            container_ref(item_blocks, tail)
        }
        Some((Step::TableCell(row, col), tail)) => {
            let Block::Table(table) = block else { return None };
            let cell = table.rows.get(*row)?.get(*col)?;
            container_ref(&cell.blocks, tail)
        }
        _ => None,
    }
}

fn paragraph_mut<'a>(blocks: &'a mut Vec<Block>, path: &[Step]) -> Option<&'a mut Paragraph> {
    let (last, parent) = path.split_last()?;
    let Step::Block(i) = last else { return None };
    let parent_blocks = container_mut(blocks, parent)?;
    match parent_blocks.get_mut(*i)? {
        Block::Paragraph(p) => Some(p),
        _ => None,
    }
}

fn paragraph_ref<'a>(blocks: &'a [Block], path: &[Step]) -> Option<&'a Paragraph> {
    let (last, parent) = path.split_last()?;
    let Step::Block(i) = last else { return None };
    let parent_blocks = container_ref(blocks, parent)?;
    match parent_blocks.get(*i)? {
        Block::Paragraph(p) => Some(p),
        _ => None,
    }
}

fn inline_flat_len(inline: &Inline) -> usize {
    match inline {
        Inline::Text { text, .. } => text.len(),
        Inline::Break => 1,
        Inline::Image(_) => IMAGE_ATOM.len_utf8(),
        Inline::ParagraphProps(_) => 0,
    }
}

fn paragraph_flat(p: &Paragraph) -> String {
    let mut out = String::new();
    for inline in &p.inlines {
        match inline {
            Inline::Text { text, .. } => out.push_str(text),
            Inline::Break => out.push('\n'),
            Inline::Image(_) => out.push(IMAGE_ATOM),
            Inline::ParagraphProps(_) => {}
        }
    }
    out
}

fn merge_inlines(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    for inline in inlines {
        match inline {
            Inline::Text { text, style } => {
                if text.is_empty() {
                    continue;
                }
                if let Some(Inline::Text { text: prev, style: prev_style }) = out.last_mut() {
                    if *prev_style == style {
                        prev.push_str(&text);
                        continue;
                    }
                }
                out.push(Inline::Text { text, style });
            }
            Inline::ParagraphProps(props) => {
                if !out.iter().any(|inline| matches!(inline, Inline::ParagraphProps(_))) {
                    out.push(Inline::ParagraphProps(props));
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn split_inlines(inlines: Vec<Inline>, at: usize) -> (Vec<Inline>, Vec<Inline>) {
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut pos = 0usize;
    for inline in inlines {
        let len = inline_flat_len(&inline);
        if pos + len <= at {
            left.push(inline);
        } else if pos >= at {
            right.push(inline);
        } else {
            match inline {
                Inline::Text { text, style } => {
                    let cut = floor_char_boundary(&text, at - pos);
                    if cut > 0 {
                        left.push(Inline::Text { text: text[..cut].to_string(), style: style.clone() });
                    }
                    if cut < text.len() {
                        right.push(Inline::Text { text: text[cut..].to_string(), style });
                    }
                }
                other => left.push(other),
            }
        }
        pos += len;
    }
    (left, right)
}

fn delete_in_paragraph(p: &mut Paragraph, from: usize, to: usize) {
    let inlines = std::mem::take(&mut p.inlines);
    let (left, rest) = split_inlines(inlines, from);
    let (_, right) = split_inlines(rest, to.saturating_sub(from));
    let mut combined = left;
    combined.extend(right);
    p.inlines = merge_inlines(combined);
}

fn modify_style_range(p: &mut Paragraph, from: usize, to: usize, f: &impl Fn(&mut TextStyle) -> bool) -> bool {
    if from >= to {
        return false;
    }
    let inlines = std::mem::take(&mut p.inlines);
    let (left, rest) = split_inlines(inlines, from);
    let (mut mid, right) = split_inlines(rest, to - from);
    let mut changed = false;
    for inline in &mut mid {
        if let Inline::Text { style, .. } = inline {
            if f(style) {
                changed = true;
            }
        }
    }
    let mut combined = left;
    combined.extend(mid);
    combined.extend(right);
    p.inlines = merge_inlines(combined);
    changed
}

fn style_at_paragraph(p: &Paragraph, offset: usize) -> TextStyle {
    let mut last: Option<TextStyle> = None;
    let mut pos = 0usize;
    for inline in &p.inlines {
        match inline {
            Inline::Text { text, style } => {
                let end = pos + text.len();
                if offset >= pos && offset < end {
                    return style.clone();
                }
                if offset == end {
                    last = Some(style.clone());
                }
            }
            _ => {
                if offset == pos {
                    if let Some(style) = &last {
                        return style.clone();
                    }
                }
            }
        }
        pos += inline_flat_len(inline);
    }
    last.unwrap_or_default()
}

fn collect_styles_in_range(p: &Paragraph, from: usize, to: usize, out: &mut Vec<TextStyle>) {
    let mut pos = 0usize;
    for inline in &p.inlines {
        let len = inline_flat_len(inline);
        if let Inline::Text { style, .. } = inline {
            let start = pos;
            let end = pos + len;
            if start < to && end > from {
                out.push(style.clone());
            }
        }
        pos += len;
    }
}

fn find_image_index(p: &Paragraph, from: usize, to: usize, collapsed: bool) -> Option<usize> {
    let mut positions = Vec::new();
    let mut pos = 0usize;
    for (idx, inline) in p.inlines.iter().enumerate() {
        let len = inline_flat_len(inline);
        if matches!(inline, Inline::Image(_)) {
            positions.push((idx, pos, pos + len));
        }
        pos += len;
    }
    if collapsed {
        if let Some((idx, _, _)) = positions.iter().find(|(_, start, _)| *start == from) {
            return Some(*idx);
        }
        if let Some((idx, _, _)) = positions.iter().find(|(_, _, end)| *end == from) {
            return Some(*idx);
        }
        None
    } else {
        positions.into_iter().find(|(_, start, end)| *start < to && *end > from).map(|(idx, _, _)| idx)
    }
}

fn count_missing_images(blocks: &[Block]) -> usize {
    let mut count = 0;
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                count += p.inlines.iter().filter(|i| matches!(i, Inline::Image(Image { source: ImageSource::Missing, .. }))).count();
            }
            Block::List(list) => {
                for item in &list.items {
                    count += count_missing_images(item);
                }
            }
            Block::Table(table) => {
                for row in &table.rows {
                    for cell in row {
                        count += count_missing_images(&cell.blocks);
                    }
                }
            }
        }
    }
    count
}

fn sanitize_card_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 200 || trimmed.chars().any(|c| c.is_control()) {
        return Err("姓名无效".into());
    }
    Ok(trimmed.to_string())
}

fn validate_card_email(email: &str) -> Result<String, String> {
    let trimmed = email.trim();
    if trimmed.is_empty()
        || trimmed.len() > 254
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
        || trimmed.chars().any(|c| matches!(c, '<' | '>' | '"' | '\'' | ';' | ',' | ':' | '(' | ')' | '[' | ']' | '\\'))
    {
        return Err("邮箱地址无效".into());
    }
    let mut parts = trimmed.split('@');
    let local = parts.next().unwrap_or("");
    let domain = parts.next().unwrap_or("");
    if local.is_empty() || domain.is_empty() || parts.next().is_some() || !domain.contains('.') {
        return Err("邮箱地址无效".into());
    }
    let href = format!("mailto:{trimmed}");
    parse::safe_href(&href).ok_or_else(|| "邮箱地址无效".to_string())?;
    Ok(trimmed.to_string())
}
