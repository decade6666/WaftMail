//! 设置里的富文本签名编辑器（撰写与签名、账号 › 编辑邮箱共用）：工具栏、可滚动编辑区、
//! 拖动调高、弹出面板（字体、字号、颜色、链接、图片、表格、更多）、右键菜单与保存所需的
//! HTML。两个设置入口都用 `crate::signature::SignatureEditor`，这里只放设置侧的界面和
//! 与账号资料一起保存的逻辑。

mod view;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::io::Read;
use std::path::Path;
use std::rc::Rc;

use gpui::{
    px, App, AppContext as _, Context, Entity, Focusable, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, ScrollHandle, SharedString,
    Subscription, Window,
};
use waftmail_rich_text::view::parse_css_color;
use waftmail_rich_text::EditorTheme;

use super::field::{Field, FieldEvent, FieldStyle};
use super::WaftApp;
use crate::i18n::Lang;
use crate::signature::{
    Align, Block, FormatState, SignatureDocument, SignatureEditor, SignatureEditorEvent, CHINESE_FONT_SIZES, MAX_IMAGE_BYTES,
};

pub(crate) use view::render_signature_control;

/// 工具栏（固定一行）的高度。
pub(crate) const SIGNATURE_TOOLBAR_HEIGHT: f32 = 36.;
/// 编辑区默认高度、最小高度与最大高度（窗口足够高时）。
pub(crate) const SIGNATURE_DEFAULT_HEIGHT: f32 = 200.;
pub(crate) const SIGNATURE_MIN_HEIGHT: f32 = 96.;
pub(crate) const SIGNATURE_MAX_HEIGHT: f32 = 480.;
/// 缺图提示或错误行的高度。
pub(crate) const SIGNATURE_NOTICE_HEIGHT: f32 = 24.;
/// 工具栏按钮间距、左右内边距与“更多”按钮宽度（布局估算与绘制共用）。
pub(crate) const SIGNATURE_TOOLBAR_GAP: f32 = 3.;
pub(crate) const SIGNATURE_TOOLBAR_PAD: f32 = 6.;
pub(crate) const SIGNATURE_MORE_WIDTH: f32 = 40.;

/// 两个设置入口：撰写与签名页，以及账号 › 编辑邮箱。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Compose,
    Accounts,
}

impl Place {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Place::Compose => "compose",
            Place::Accounts => "accounts",
        }
    }
}

/// 打开的弹出面板；一次只开一个。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Popover {
    Font,
    Size,
    TextColor,
    BackgroundColor,
    Link,
    Image,
    Table,
    More,
}

/// 工具栏与弹出面板的动作。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Action {
    ToggleBold,
    ToggleItalic,
    ToggleUnderline,
    ToggleStrike,
    SetAlign(Align),
    BulletList,
    OrderedList,
    ClearFormatting,
    Undo,
    Redo,
    Clear,
    InsertCard,
    Open(Popover),
    ClosePopover,
    SetFont(Option<&'static str>),
    SetSize(f32),
    AutoTextColor,
    AutoBackground,
    SetColor(&'static str),
    ApplyColor,
    ApplyLink,
    RemoveLink,
    InsertImage,
    ReplaceImage,
    FillMissingImage,
    RemoveImage,
    ScaleImage(u32),
    FitImage,
    InsertTable(usize, usize),
    RemoveTable,
}

/// 工具栏首排的优先操作（按用户参考图的顺序）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolbarItem {
    Font,
    Size,
    Bold,
    Italic,
    Underline,
    Color,
    AlignLeft,
    AlignCenter,
    AlignRight,
    Card,
    Image,
    Link,
}

impl ToolbarItem {
    pub(crate) const PRIMARY: [ToolbarItem; 12] = [
        ToolbarItem::Font,
        ToolbarItem::Size,
        ToolbarItem::Bold,
        ToolbarItem::Italic,
        ToolbarItem::Underline,
        ToolbarItem::Color,
        ToolbarItem::AlignLeft,
        ToolbarItem::AlignCenter,
        ToolbarItem::AlignRight,
        ToolbarItem::Card,
        ToolbarItem::Image,
        ToolbarItem::Link,
    ];

    pub(crate) fn key(self) -> &'static str {
        match self {
            ToolbarItem::Font => "font",
            ToolbarItem::Size => "size",
            ToolbarItem::Bold => "bold",
            ToolbarItem::Italic => "italic",
            ToolbarItem::Underline => "underline",
            ToolbarItem::Color => "color",
            ToolbarItem::AlignLeft => "align-left",
            ToolbarItem::AlignCenter => "align-center",
            ToolbarItem::AlignRight => "align-right",
            ToolbarItem::Card => "card",
            ToolbarItem::Image => "image",
            ToolbarItem::Link => "link",
        }
    }

    /// 按钮宽度，布局与绘制共用同一数值。
    pub(crate) fn width(self) -> f32 {
        match self {
            ToolbarItem::Font => 68.,
            ToolbarItem::Size => 44.,
            ToolbarItem::Bold | ToolbarItem::Italic | ToolbarItem::Underline => 24.,
            ToolbarItem::Color => 48.,
            ToolbarItem::AlignLeft | ToolbarItem::AlignCenter | ToolbarItem::AlignRight => 24.,
            ToolbarItem::Card | ToolbarItem::Image | ToolbarItem::Link => 36.,
        }
    }

    pub(crate) fn action(self) -> Action {
        match self {
            ToolbarItem::Font => Action::Open(Popover::Font),
            ToolbarItem::Size => Action::Open(Popover::Size),
            ToolbarItem::Bold => Action::ToggleBold,
            ToolbarItem::Italic => Action::ToggleItalic,
            ToolbarItem::Underline => Action::ToggleUnderline,
            ToolbarItem::Color => Action::Open(Popover::TextColor),
            ToolbarItem::AlignLeft => Action::SetAlign(Align::Left),
            ToolbarItem::AlignCenter => Action::SetAlign(Align::Center),
            ToolbarItem::AlignRight => Action::SetAlign(Align::Right),
            ToolbarItem::Card => Action::InsertCard,
            ToolbarItem::Image => Action::Open(Popover::Image),
            ToolbarItem::Link => Action::Open(Popover::Link),
        }
    }
}

/// “更多”里始终提供的额外操作。
pub(crate) const MORE_EXTRA_ACTIONS: [Action; 13] = [
    Action::ToggleStrike,
    Action::Open(Popover::BackgroundColor),
    Action::BulletList,
    Action::OrderedList,
    Action::Open(Popover::Table),
    Action::RemoveTable,
    Action::ClearFormatting,
    Action::Undo,
    Action::Redo,
    Action::Clear,
    Action::InsertImage,
    Action::ReplaceImage,
    Action::RemoveImage,
];

/// 首排能放下的操作，以及放进“更多”的其余操作。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolbarPlan {
    pub visible: Vec<ToolbarItem>,
    pub hidden: Vec<ToolbarItem>,
}

/// 卡片内容宽度 → 工具栏首排可见项与“更多”项。输入 `box_width` 是编辑框的外宽（含 1px
/// 边框），与 `compose_page` / `profile_editor` 里的 `px(16.)` 内边距一致。
pub(crate) fn toolbar_layout(box_width: f32) -> ToolbarPlan {
    let inner = (box_width - 2.).max(0.);
    let available = (inner - 2. * SIGNATURE_TOOLBAR_PAD - SIGNATURE_MORE_WIDTH - SIGNATURE_TOOLBAR_GAP).max(0.);
    let mut used = 0.;
    let mut visible = Vec::new();
    let mut hidden = Vec::new();
    for item in ToolbarItem::PRIMARY {
        let width = item.width();
        let needed = if visible.is_empty() { width } else { width + SIGNATURE_TOOLBAR_GAP };
        if hidden.is_empty() && used + needed <= available {
            used += needed;
            visible.push(item);
        } else {
            hidden.push(item);
        }
    }
    ToolbarPlan { visible, hidden }
}

/// 设置对话框页面的栏宽（`view.rs` 的 `settings_cards` 测量宽度）：窗口宽减去外边距、
/// 导航栏和页边距，最宽 820。
pub(crate) fn signature_column_width(viewport_width: f32) -> f32 {
    ((viewport_width - 32.).min(820.) - 2. - 196. - 56.).max(0.)
}

/// 签名编辑框的外宽：页面栏宽减去卡片左右 `px(16.)`。
pub(crate) fn signature_box_width(viewport_width: f32) -> f32 {
    (signature_column_width(viewport_width) - 32.).max(0.)
}

/// 编辑区可用宽度：去掉 1px 边框和右侧 10px 滚动条槽。
pub(crate) fn signature_editor_width(viewport_width: f32) -> f32 {
    (signature_box_width(viewport_width) - 2. - crate::scrollbar::GUTTER).max(40.)
}

/// “适应宽度”的图片宽度：编辑区宽度再留出一点内边距。
pub(crate) fn signature_fit_width(viewport_width: f32) -> u32 {
    (signature_editor_width(viewport_width) - 24.).max(40.).round() as u32
}

/// 编辑区上限随窗口高度：一半窗口高，限制在 96 到 480。
pub(crate) fn signature_max_height(window_height: f32) -> f32 {
    ((window_height * 0.5).round()).clamp(SIGNATURE_MIN_HEIGHT, SIGNATURE_MAX_HEIGHT)
}

/// 本次打开期间的高度，限制在上限内。
pub(crate) fn clamp_signature_height(height: f32, window_height: f32) -> f32 {
    height.clamp(SIGNATURE_MIN_HEIGHT, signature_max_height(window_height))
}

/// 从按下时的高度拖动 `dy` 后的高度。
pub(crate) fn signature_height_after_drag(start_height: f32, dy: f32, window_height: f32) -> f32 {
    clamp_signature_height(start_height + dy, window_height)
}

/// 整个编辑框的高度（测量与绘制共用）：边框 + 工具栏 + 编辑区 + 缺图提示 / 错误行。
pub(crate) fn signature_box_height(viewport_height: f32, notice: bool, error: bool) -> f32 {
    let extra = if notice { SIGNATURE_NOTICE_HEIGHT } else { 0. } + if error { SIGNATURE_NOTICE_HEIGHT } else { 0. };
    2. + SIGNATURE_TOOLBAR_HEIGHT + viewport_height + extra
}

/// 字体选择：中文名与 CSS 字体名。
pub(crate) const FONT_FAMILIES: &[(&str, &str)] = &[
    ("微软雅黑", crate::signature::DEFAULT_FONT_FAMILY),
    ("宋体", "SimSun"),
    ("黑体", "SimHei"),
    ("楷体", "KaiTi"),
    ("仿宋", "FangSong"),
    ("Arial", "Arial"),
    ("Times New Roman", "Times New Roman"),
    ("Georgia", "Georgia"),
    ("Verdana", "Verdana"),
    ("Courier New", "Courier New"),
];

fn format_pt(pt: f32) -> String {
    let rounded = (pt * 100.).round() / 100.;
    if rounded.fract() == 0. {
        format!("{}", rounded as i64)
    } else {
        let s = format!("{rounded:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// 字体按钮上显示的字体名：未设置时显示默认的微软雅黑；按界面语言显示中文名或 CSS 名。
pub(crate) fn font_family_label(family: Option<&str>, lang: Lang) -> String {
    let default = FONT_FAMILIES[0];
    let shown = |label: &str, css: &str| if lang.is_cjk() { label.to_owned() } else { css.to_owned() };
    let Some(family) = family else { return shown(default.0, default.1) };
    FONT_FAMILIES
        .iter()
        .find(|(_, css)| family == *css || family.starts_with(&format!("{css},")))
        .map(|(label, css)| shown(label, css))
        .unwrap_or_else(|| family.to_owned())
}

/// 字号选择：中文字号（小四 = 12pt、五号 = 10.5pt 等）加常用磅值，按磅值从小到大。
pub(crate) fn font_size_choices() -> Vec<(f32, String)> {
    let mut choices: Vec<(f32, String)> = CHINESE_FONT_SIZES.iter().map(|(name, pt)| (*pt, (*name).to_owned())).collect();
    for pt in [8.0_f32, 9.0, 10.0, 11.0, 13.0, 20.0, 28.0, 32.0, 48.0, 72.0] {
        if !choices.iter().any(|(existing, _)| (existing - pt).abs() < 0.01) {
            choices.push((pt, format!("{} pt", format_pt(pt))));
        }
    }
    choices.sort_by(|a, b| a.0.total_cmp(&b.0));
    choices
}

/// 字号按钮与列表里显示的字号：未设置时显示参考图里的小四（12pt）；中文界面用中文字号名，
/// 其他语言用磅值。
pub(crate) fn font_size_label(size_pt: Option<f32>, lang: Lang) -> String {
    let pt = size_pt.unwrap_or(crate::signature::DEFAULT_FONT_PT);
    if lang.is_cjk() {
        if let Some((name, _)) = CHINESE_FONT_SIZES.iter().find(|(_, value)| (*value - pt).abs() < 0.01) {
            return (*name).to_owned();
        }
    }
    format!("{} pt", format_pt(pt))
}

/// 颜色面板里的常用颜色。
pub(crate) const COLOR_SWATCHES: &[&str] = &["#000000", "#ffffff", "#dc2626", "#ea580c", "#d97706", "#16a34a", "#2563eb", "#7c3aed", "#db2777", "#64748b"];

/// 把模型里的颜色（`rgb(18, 89, 170)`、颜色名或 `#hex`）写成颜色输入框里的 `#rrggbb`。
pub(crate) fn color_input_value(color: Option<&str>) -> String {
    let Some(color) = color else { return String::new() };
    if color.starts_with('#') {
        return color.to_owned();
    }
    match parse_css_color(color) {
        Some(parsed) => {
            let rgba: gpui::Rgba = parsed.into();
            let channel = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
            format!("#{:02x}{:02x}{:02x}", channel(rgba.r), channel(rgba.g), channel(rgba.b))
        }
        None => color.to_owned(),
    }
}

/// 右键菜单里由签名编辑器执行的动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuAction {
    Cut,
    Copy,
    Paste,
    PastePlain,
    PasteHtmlSource,
    SelectAll,
    Undo,
    Redo,
    Delete,
    Bold,
    Italic,
    Underline,
}

/// 文本菜单的选择 → 编辑器动作；不适用于签名的项（查找、朗读等）返回 None。
pub(crate) fn context_menu_action(choice: &crate::text_menu::Choice) -> Option<MenuAction> {
    use crate::text_menu::{Choice, Command};
    let Choice::Command(command) = choice else { return None };
    Some(match command {
        Command::Cut => MenuAction::Cut,
        Command::Copy => MenuAction::Copy,
        Command::Paste => MenuAction::Paste,
        Command::PasteAsPlainText => MenuAction::PastePlain,
        Command::PasteHtmlSource => MenuAction::PasteHtmlSource,
        Command::SelectAll => MenuAction::SelectAll,
        Command::Undo => MenuAction::Undo,
        Command::Redo => MenuAction::Redo,
        Command::Delete => MenuAction::Delete,
        Command::Bold => MenuAction::Bold,
        Command::Italic => MenuAction::Italic,
        Command::Underline => MenuAction::Underline,
        _ => return None,
    })
}

/// 手动选择的 Logo：先看文件大小，再最多读 1 MiB + 1 字节，最后校验图片头、尺寸和像素。
pub(crate) fn read_signature_image_file(path: &Path) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|_| "无法读取图片文件".to_string())?;
    if file.metadata().ok().is_some_and(|meta| meta.len() > MAX_IMAGE_BYTES as u64) {
        return Err("单张签名图片不能超过 1 MB".into());
    }
    let mut bytes = Vec::new();
    file.take((MAX_IMAGE_BYTES + 1) as u64).read_to_end(&mut bytes).map_err(|_| "无法读取图片文件".to_string())?;
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("单张签名图片不能超过 1 MB".into());
    }
    waftmail_core::AccountProfile::validate_signature_image(&bytes)?;
    Ok(bytes)
}

/// 右下角拖动调高的状态。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ResizeDrag {
    pub start_y: f32,
    pub start_height: f32,
}

/// 编辑器的界面状态（不含 GPUI 实体，可直接测试）。
pub(crate) struct SignatureUi {
    pub height: f32,
    pub dark: bool,
    pub popover: Option<Popover>,
    pub resize: Option<ResizeDrag>,
    pub error: Option<String>,
    pub initial: SignatureDocument,
    pub original_html: Option<String>,
}

impl SignatureUi {
    pub(crate) fn new(initial: SignatureDocument, original_html: Option<String>, dark: bool) -> Self {
        SignatureUi { height: SIGNATURE_DEFAULT_HEIGHT, dark, popover: None, resize: None, error: None, initial, original_html }
    }

    pub(crate) fn open_popover(&mut self, popover: Popover) {
        self.popover = if self.popover == Some(popover) { None } else { Some(popover) };
    }

    pub(crate) fn close_popover(&mut self) {
        self.popover = None;
    }

    pub(crate) fn start_resize(&mut self, y: f32) {
        self.resize = Some(ResizeDrag { start_y: y, start_height: self.height });
    }

    /// 拖动中更新高度；返回高度是否改变。
    pub(crate) fn drag_resize(&mut self, y: f32, window_height: f32) -> bool {
        let Some(drag) = self.resize else { return false };
        let next = signature_height_after_drag(drag.start_height, y - drag.start_y, window_height);
        let changed = (next - self.height).abs() > 0.01;
        self.height = next;
        changed
    }

    pub(crate) fn end_resize(&mut self) -> bool {
        self.resize.take().is_some()
    }

    /// 窗口变小后把高度收进上限；返回高度是否改变。
    pub(crate) fn clamp_height(&mut self, window_height: f32) -> bool {
        let next = clamp_signature_height(self.height, window_height);
        let changed = (next - self.height).abs() > 0.01;
        self.height = next;
        changed
    }

    pub(crate) fn set_dark(&mut self, dark: bool) -> bool {
        let changed = self.dark != dark;
        self.dark = dark;
        changed
    }

    /// 保存时附带的 HTML：内容未变时沿用读到的值（旧纯文本签名仍不写格式）；清空后为
    /// None；其余情况保存当前文档的规范 HTML（只改格式、只有图片、文字为空都算）。
    pub(crate) fn updated_html(&self, doc: &SignatureDocument, html: String) -> Option<String> {
        if doc == &self.initial {
            self.original_html.clone()
        } else if document_is_empty(doc) {
            None
        } else {
            Some(html)
        }
    }
}

/// 一个设置入口里的签名编辑控件：实体、滚动状态、输入框与订阅。
pub(crate) struct SignatureControl {
    pub ui: SignatureUi,
    pub editor: Entity<SignatureEditor>,
    pub scroll: ScrollHandle,
    pub link_input: Entity<Field>,
    pub color_input: Entity<Field>,
    /// 上一帧滚动区的最大偏移；变化时请求下一帧，滚动条随内容出现或消失。
    pub last_max_offset: Rc<Cell<Pixels>>,
    _subscriptions: Vec<Subscription>,
}

impl SignatureControl {
    pub(crate) fn new(
        place: Place,
        initial: SignatureDocument,
        original_html: Option<String>,
        placeholder: String,
        style: FieldStyle,
        dark: bool,
        window: &mut Window,
        cx: &mut Context<WaftApp>,
    ) -> Self {
        let theme = editor_theme(dark);
        let editor = cx.new(|cx| {
            let mut editor = SignatureEditor::new(initial.clone(), placeholder, window, cx);
            editor.set_theme(Some(theme), cx);
            editor
        });
        let scroll = ScrollHandle::new();
        editor.update(cx, |editor, _| editor.set_scroll_handle(Some(scroll.clone())));
        editor.update(cx, |editor, cx| editor.set_min_height(px(SIGNATURE_DEFAULT_HEIGHT), cx));
        let link_input = cx.new(|cx| {
            let mut field = Field::new("https://example.com", false, style, window, cx);
            field.tab_stop = true;
            field
        });
        let color_input = cx.new(|cx| {
            let mut field = Field::new("#1259aa", false, style, window, cx);
            field.tab_stop = true;
            field
        });
        let subscriptions = vec![
            cx.subscribe_in(&editor, window, move |app, _, event: &SignatureEditorEvent, _window, cx| app.signature_editor_event(place, event, cx)),
            cx.subscribe_in(&link_input, window, move |app, _, event: &FieldEvent, window, cx| match event {
                FieldEvent::Submitted => app.signature_action(place, Action::ApplyLink, window, cx),
                _ => cx.notify(),
            }),
            cx.subscribe_in(&color_input, window, move |app, _, event: &FieldEvent, window, cx| match event {
                FieldEvent::Submitted => app.signature_action(place, Action::ApplyColor, window, cx),
                _ => cx.notify(),
            }),
        ];
        SignatureControl {
            ui: SignatureUi::new(initial, original_html, dark),
            editor,
            scroll,
            link_input,
            color_input,
            last_max_offset: Rc::new(Cell::new(px(0.))),
            _subscriptions: subscriptions,
        }
    }

    /// 保存时附带的 HTML（见 [`SignatureUi::updated_html`]）。
    pub(crate) fn updated_html(&self, doc: &SignatureDocument, html: String) -> Option<String> {
        self.ui.updated_html(doc, html)
    }
}

/// 只有空段落（没有文字、图片或块）的文档视为清空。
fn document_is_empty(doc: &SignatureDocument) -> bool {
    doc.blocks.iter().all(|block| matches!(block, Block::Paragraph(paragraph) if paragraph.inlines.is_empty()))
}

/// 读取签名文档：有已保存且能解析的格式时用它，否则把纯文本按字面导入（旧签名不解析
/// HTML 标签）。原格式值保留作保存时的比较依据，避免无法解析的旧格式卡住保存。
pub(crate) fn load_signature_document(plain: &str, original_html: Option<String>) -> (SignatureDocument, Option<String>) {
    if let Some(html) = original_html.as_deref() {
        if let Ok(document) = SignatureDocument::from_html(html) {
            return (document, original_html);
        }
    }
    (SignatureDocument::from_plain(plain), original_html)
}

pub(crate) fn editor_theme(dark: bool) -> EditorTheme {
    if dark { EditorTheme::dark() } else { EditorTheme::light() }
}

/// 选中图片或缺失占位后，替换 / 删除 / 缩放等动作的可用状态。
pub(crate) fn image_actions_enabled(fs: &FormatState, missing: bool) -> (bool, bool) {
    (fs.at_image || missing, fs.at_image)
}

impl WaftApp {
    pub(crate) fn signature_control(&self, place: Place) -> Option<&SignatureControl> {
        match place {
            Place::Compose => self.settings.signature.as_ref().map(|editor| &editor.body),
            Place::Accounts => self.mail.accounts_page.editor.as_ref().filter(|editor| !editor.closing).map(|editor| &editor.signature),
        }
    }

    pub(crate) fn signature_control_mut(&mut self, place: Place) -> Option<&mut SignatureControl> {
        match place {
            Place::Compose => self.settings.signature.as_mut().map(|editor| &mut editor.body),
            Place::Accounts => self.mail.accounts_page.editor.as_mut().filter(|editor| !editor.closing).map(|editor| &mut editor.signature),
        }
    }

    pub(super) fn signature_editor(&self, place: Place) -> Option<Entity<SignatureEditor>> {
        self.signature_control(place).map(|control| control.editor.clone())
    }

    /// 名片用的姓名与邮箱：当前显示的姓名（空时用邮箱）和账号邮箱。
    fn signature_identity(&self, place: Place, cx: &App) -> (String, String) {
        let (typed, email) = match place {
            Place::Compose => match self.settings.signature.as_ref() {
                Some(editor) => (editor.name.read(cx).text().to_owned(), editor.email.clone()),
                None => (String::new(), String::new()),
            },
            Place::Accounts => match self.mail.accounts_page.editor.as_ref() {
                Some(editor) => {
                    let email = self.mail.details.iter().find(|account| account.id == editor.account).map(|account| account.email.clone()).unwrap_or_default();
                    (editor.name.read(cx).text().to_owned(), email)
                }
                None => (String::new(), String::new()),
            },
        };
        let trimmed = typed.trim();
        let name = if trimmed.is_empty() { email.clone() } else { trimmed.to_owned() };
        (name, email)
    }

    fn focus_signature(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.signature_editor(place) {
            editor.update(cx, |editor, cx| editor.focus(window, cx));
        }
    }

    fn finish_signature_action(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(control) = self.signature_control_mut(place) {
            control.ui.close_popover();
        }
        self.focus_signature(place, window, cx);
        cx.notify();
    }

    fn signature_record(&mut self, place: Place, result: Result<(), String>, close_popover: bool, window: &mut Window, cx: &mut Context<Self>) {
        match result {
            Ok(()) => {
                if let Some(control) = self.signature_control_mut(place) {
                    control.ui.error = None;
                    if close_popover {
                        control.ui.close_popover();
                    }
                }
                self.focus_signature(place, window, cx);
            }
            Err(err) => {
                let text = self.lang.diagnostic(&err);
                if let Some(control) = self.signature_control_mut(place) {
                    control.ui.error = Some(text);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn signature_editor_event(&mut self, place: Place, event: &SignatureEditorEvent, cx: &mut Context<Self>) {
        match event {
            SignatureEditorEvent::Changed => {
                if let Some(control) = self.signature_control_mut(place) {
                    control.ui.error = None;
                }
            }
            SignatureEditorEvent::Error(message) => {
                let text = self.lang.diagnostic(message);
                if let Some(control) = self.signature_control_mut(place) {
                    control.ui.error = Some(text);
                }
            }
            SignatureEditorEvent::SelectionChanged | SignatureEditorEvent::Focused | SignatureEditorEvent::Blurred => {}
        }
        cx.notify();
    }

    /// 工具栏、弹出面板与图片按钮的动作；选中区存在编辑器里，点击按钮不会丢选区。
    pub(crate) fn signature_action(&mut self, place: Place, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.signature_editor(place) else { return };
        if let Some(control) = self.signature_control_mut(place) {
            control.ui.error = None;
        }
        match action {
            Action::ToggleBold => {
                editor.update(cx, |editor, cx| {
                    editor.toggle_bold(window, cx);
                });
                self.finish_signature_action(place, window, cx);
            }
            Action::ToggleItalic => {
                editor.update(cx, |editor, cx| {
                    editor.toggle_italic(window, cx);
                });
                self.finish_signature_action(place, window, cx);
            }
            Action::ToggleUnderline => {
                editor.update(cx, |editor, cx| {
                    editor.toggle_underline(window, cx);
                });
                self.finish_signature_action(place, window, cx);
            }
            Action::ToggleStrike => {
                editor.update(cx, |editor, cx| {
                    editor.toggle_strike(window, cx);
                });
                self.finish_signature_action(place, window, cx);
            }
            Action::SetAlign(align) => {
                editor.update(cx, |editor, cx| {
                    editor.set_alignment(align, window, cx);
                });
                self.finish_signature_action(place, window, cx);
            }
            Action::BulletList => {
                editor.update(cx, |editor, cx| {
                    editor.toggle_bullet_list(window, cx);
                });
                self.finish_signature_action(place, window, cx);
            }
            Action::OrderedList => {
                editor.update(cx, |editor, cx| {
                    editor.toggle_ordered_list(window, cx);
                });
                self.finish_signature_action(place, window, cx);
            }
            Action::ClearFormatting => {
                editor.update(cx, |editor, cx| {
                    editor.clear_formatting(window, cx);
                });
                self.finish_signature_action(place, window, cx);
            }
            Action::Undo => {
                editor.update(cx, |editor, cx| {
                    editor.undo(window, cx);
                });
                self.finish_signature_action(place, window, cx);
            }
            Action::Redo => {
                editor.update(cx, |editor, cx| {
                    editor.redo(window, cx);
                });
                self.finish_signature_action(place, window, cx);
            }
            Action::Clear => {
                editor.update(cx, |editor, cx| {
                    editor.clear(window, cx);
                });
                self.finish_signature_action(place, window, cx);
            }
            Action::InsertCard => {
                let (name, email) = self.signature_identity(place, cx);
                let result = editor.update(cx, |editor, cx| editor.insert_card(&name, &email, window, cx));
                self.signature_record(place, result, true, window, cx);
            }
            Action::Open(popover) => {
                let state = editor.read(cx).format_state();
                let mut focus_field = None;
                let mut opened = false;
                if let Some(control) = self.signature_control_mut(place) {
                    control.ui.open_popover(popover);
                    opened = control.ui.popover.is_some();
                    if opened {
                        match popover {
                            Popover::Link => {
                                let value = state.link.clone().unwrap_or_default();
                                let field = control.link_input.clone();
                                field.update(cx, |field, cx| field.set_text(&value, cx));
                                focus_field = Some(field);
                            }
                            Popover::TextColor => {
                                let value = color_input_value(state.color.as_deref());
                                let field = control.color_input.clone();
                                field.update(cx, |field, cx| field.set_text(&value, cx));
                                focus_field = Some(field);
                            }
                            Popover::BackgroundColor => {
                                let value = color_input_value(state.background.as_deref());
                                let field = control.color_input.clone();
                                field.update(cx, |field, cx| field.set_text(&value, cx));
                                focus_field = Some(field);
                            }
                            _ => {}
                        }
                    }
                }
                if let Some(field) = focus_field {
                    window.focus(&field.focus_handle(cx), cx);
                } else if !opened {
                    self.focus_signature(place, window, cx);
                }
                cx.notify();
            }
            Action::ClosePopover => {
                if let Some(control) = self.signature_control_mut(place) {
                    control.ui.close_popover();
                }
                self.focus_signature(place, window, cx);
                cx.notify();
            }
            Action::SetFont(family) => {
                let result = editor.update(cx, |editor, cx| editor.set_font_family(family, window, cx));
                self.signature_record(place, result, true, window, cx);
            }
            Action::SetSize(pt) => {
                let result = editor.update(cx, |editor, cx| editor.set_font_size_pt(Some(pt), window, cx));
                self.signature_record(place, result, true, window, cx);
            }
            Action::AutoTextColor => {
                let result = editor.update(cx, |editor, cx| editor.set_text_color(None, window, cx));
                self.signature_record(place, result, true, window, cx);
            }
            Action::AutoBackground => {
                let result = editor.update(cx, |editor, cx| editor.set_background_color(None, window, cx));
                self.signature_record(place, result, true, window, cx);
            }
            Action::SetColor(value) => {
                let target = self.signature_control(place).and_then(|control| control.ui.popover);
                let result = match target {
                    Some(Popover::TextColor) => editor.update(cx, |editor, cx| editor.set_text_color(Some(value), window, cx)),
                    Some(Popover::BackgroundColor) => editor.update(cx, |editor, cx| editor.set_background_color(Some(value), window, cx)),
                    _ => return,
                };
                self.signature_record(place, result, true, window, cx);
            }
            Action::ApplyColor => {
                let (target, value) = match self.signature_control(place) {
                    Some(control) => (control.ui.popover, control.color_input.read(cx).text().to_owned()),
                    None => return,
                };
                let result = match target {
                    Some(Popover::TextColor) => editor.update(cx, |editor, cx| editor.set_text_color(Some(&value), window, cx)),
                    Some(Popover::BackgroundColor) => editor.update(cx, |editor, cx| editor.set_background_color(Some(&value), window, cx)),
                    _ => return,
                };
                self.signature_record(place, result, true, window, cx);
            }
            Action::ApplyLink => {
                let href = self.signature_control(place).map(|control| control.link_input.read(cx).text().to_owned()).unwrap_or_default();
                let result = editor.update(cx, |editor, cx| editor.set_link(&href, window, cx));
                self.signature_record(place, result, true, window, cx);
            }
            Action::RemoveLink => {
                editor.update(cx, |editor, cx| {
                    editor.remove_link(window, cx);
                });
                self.signature_record(place, Ok(()), true, window, cx);
            }
            Action::InsertImage => {
                if let Some(control) = self.signature_control_mut(place) {
                    control.ui.close_popover();
                }
                self.pick_signature_image(place, false, window, cx);
            }
            Action::ReplaceImage => {
                let (at_image, missing) = {
                    let editor = editor.read(cx);
                    (editor.format_state().at_image, editor.has_missing_image())
                };
                if at_image {
                    self.pick_signature_image(place, true, window, cx);
                } else if missing {
                    editor.update(cx, |editor, cx| {
                        editor.select_first_missing_image(window, cx);
                    });
                    self.pick_signature_image(place, true, window, cx);
                } else {
                    let text = self.lang.diagnostic("没有选中的签名图片");
                    if let Some(control) = self.signature_control_mut(place) {
                        control.ui.error = Some(text);
                    }
                    cx.notify();
                }
            }
            Action::FillMissingImage => {
                let selected = editor.update(cx, |editor, cx| editor.select_first_missing_image(window, cx));
                if selected {
                    self.pick_signature_image(place, true, window, cx);
                }
            }
            Action::RemoveImage => {
                editor.update(cx, |editor, cx| {
                    editor.remove_image(window, cx);
                });
                self.signature_record(place, Ok(()), true, window, cx);
            }
            Action::ScaleImage(width) => {
                let result = editor.update(cx, |editor, cx| editor.scale_image_to_width(width, window, cx));
                self.signature_record(place, result, true, window, cx);
            }
            Action::FitImage => {
                let width = signature_fit_width(f32::from(window.viewport_size().width));
                let result = editor.update(cx, |editor, cx| editor.scale_image_to_width(width, window, cx));
                self.signature_record(place, result, true, window, cx);
            }
            Action::InsertTable(rows, cols) => {
                let result = editor.update(cx, |editor, cx| editor.insert_table(rows, cols, window, cx));
                self.signature_record(place, result, true, window, cx);
            }
            Action::RemoveTable => {
                editor.update(cx, |editor, cx| {
                    editor.remove_table(window, cx);
                });
                self.signature_record(place, Ok(()), true, window, cx);
            }
        }
    }

    fn pick_signature_image(&mut self, place: Place, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = Some(SharedString::from(self.lang.t("选择图片")));
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update_in(cx, |app, window, cx| app.signature_image_chosen(place, replace, &path, window, cx));
        })
        .detach();
    }

    fn signature_image_chosen(&mut self, place: Place, replace: bool, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.signature_editor(place) else { return };
        let result = read_signature_image_file(path).and_then(|bytes| {
            if replace {
                editor.update(cx, |editor, cx| editor.replace_image_bytes(&bytes, window, cx))
            } else {
                editor.update(cx, |editor, cx| editor.insert_image_bytes(&bytes, window, cx))
            }
        });
        self.signature_record(place, result, true, window, cx);
    }

    pub(crate) fn signature_resize_started(&mut self, place: Place, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if let Some(control) = self.signature_control_mut(place) {
            control.ui.start_resize(f32::from(event.position.y));
            cx.notify();
        }
        cx.stop_propagation();
    }

    pub(crate) fn signature_resize_moved(&mut self, place: Place, event: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        let window_height = f32::from(window.viewport_size().height);
        let Some(control) = self.signature_control_mut(place) else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            if control.ui.end_resize() {
                cx.notify();
            }
            return;
        }
        if control.ui.drag_resize(f32::from(event.position.y), window_height) {
            let height = control.ui.height;
            let editor = control.editor.clone();
            editor.update(cx, |editor, cx| editor.set_min_height(px(height), cx));
            cx.notify();
        }
    }

    pub(crate) fn signature_resize_ended(&mut self, place: Place, cx: &mut Context<Self>) {
        if let Some(control) = self.signature_control_mut(place) {
            if control.ui.end_resize() {
                cx.notify();
            }
        }
    }

    /// 编辑区的右键菜单：粘贴（HTML 或纯文本）、复制、剪切、撤销、重做、全选与格式。
    pub(crate) fn signature_context_menu(&mut self, place: Place, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.signature_editor(place) else { return };
        let (text, selected, state) = {
            let editor = editor.read(cx);
            let selection = editor.selection_state();
            (editor.flat_text(), selection.from()..selection.to(), editor.format_state())
        };
        let request = crate::text_menu::Request {
            at: event.position,
            text,
            selected,
            kind: crate::text_menu::FieldKind::Rich,
            selection_bounds: gpui::Bounds::new(event.position, gpui::size(px(0.), px(16.))),
            font_size: 13.,
            marks: [state.bold, state.italic, state.underline],
            spellcheck: false,
            can_undo: state.can_undo,
            can_redo: state.can_redo,
        };
        let target = editor.clone();
        crate::text_menu::open(request, window, cx, move |_app, choice, window, cx| {
            let Some(action) = context_menu_action(&choice) else { return };
            target.update(cx, |editor, cx| match action {
                MenuAction::Cut => editor.cut_selection(window, cx),
                MenuAction::Copy => editor.copy_selection(cx),
                MenuAction::Paste => {
                    let _ = editor.paste_clipboard(window, cx);
                }
                MenuAction::PastePlain => {
                    editor.paste_clipboard_plain(window, cx);
                }
                MenuAction::PasteHtmlSource => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        editor.paste_html_source(&text, window, cx);
                    }
                }
                MenuAction::SelectAll => editor.select_all(window, cx),
                MenuAction::Undo => {
                    editor.undo(window, cx);
                }
                MenuAction::Redo => {
                    editor.redo(window, cx);
                }
                MenuAction::Delete => {
                    editor.insert_text("", window, cx);
                }
                MenuAction::Bold => {
                    editor.toggle_bold(window, cx);
                }
                MenuAction::Italic => {
                    editor.toggle_italic(window, cx);
                }
                MenuAction::Underline => {
                    editor.toggle_underline(window, cx);
                }
            });
            target.update(cx, |editor, cx| editor.focus(window, cx));
        });
        cx.stop_propagation();
    }

    /// 主题或窗口大小变化后同步编辑器的配色、最小高度与高度上限。
    pub(crate) fn sync_signature_controls(&mut self, window: &Window, cx: &mut Context<Self>) {
        let window_height = f32::from(window.viewport_size().height);
        let dark = self.theme().dark;
        for place in [Place::Compose, Place::Accounts] {
            let Some(control) = self.signature_control_mut(place) else { continue };
            let clamped = control.ui.clamp_height(window_height);
            let themed = control.ui.set_dark(dark);
            if clamped || themed {
                let height = control.ui.height;
                let theme = editor_theme(dark);
                let editor = control.editor.clone();
                editor.update(cx, |editor, cx| {
                    if themed {
                        editor.set_theme(Some(theme), cx);
                    }
                    if clamped {
                        editor.set_min_height(px(height), cx);
                    }
                });
                cx.notify();
            }
        }
    }
}
