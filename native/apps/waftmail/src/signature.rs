//! 签名文档：安全可编辑的富文本模型、HTML 导入、规范序列化、Windows 剪贴板与编辑视图。

#[cfg(test)]
mod tests;

#[cfg(test)]
mod b2_tests;
#[cfg(test)]
mod clipboard_tests;
#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod layout_tests;

#[cfg(any(test, feature = "e2e-drivers"))]
pub(crate) const OFFICE_DEMO: &str = include_str!("signature/office_demo.html");

pub(crate) const DEFAULT_FONT_FAMILY: &str = "Microsoft YaHei";
pub(crate) const DEFAULT_FONT_PT: f32 = 12.;
pub(crate) const MAX_HTML_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const MAX_IMAGE_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_TOTAL_IMAGE_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const MAX_IMAGES: usize = 8;
pub(crate) const MAX_NESTING: usize = 32;

/// 图片校验回调：默认走 `AccountProfile::validate_signature_image`，测试可注入拒绝逻辑。
pub(crate) type ImageValidator<'a> = &'a dyn Fn(&[u8]) -> Result<(), String>;

#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct SignatureDocument {
    pub(crate) blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Block {
    Paragraph(Paragraph),
    List(List),
    Table(Table),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct Paragraph {
    pub(crate) align: Align,
    pub(crate) inlines: Vec<Inline>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Inline {
    Text { text: String, style: TextStyle },
    Break,
    Image(Image),
    /// 导入的段落级版式（如 Office 的 margin:0、分隔条底色与基础字号）。只放在段落开头，
    /// 不占纯文字偏移，也不出现在导出的标签里。
    ParagraphProps(ParagraphProps),
}

/// 段落级版式属性：只由导入 HTML 的段落元素提供，工具栏不编辑。
#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct ParagraphProps {
    pub(crate) margin_zero: bool,
    pub(crate) background: Option<String>,
    pub(crate) font_size_pt: Option<f32>,
}

/// 受限的宽度值：px、pt 或百分比，范围在解析和发送校验时都收紧。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Width {
    Px(f32),
    Pt(f32),
    Percent(f32),
}

/// 单元格内边距（pt），由 `padding` 简写解析。
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct CellPadding {
    pub(crate) top: f32,
    pub(crate) right: f32,
    pub(crate) bottom: f32,
    pub(crate) left: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VerticalAlign {
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct TextStyle {
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) underline: bool,
    pub(crate) strike: bool,
    pub(crate) color: Option<String>,
    pub(crate) background: Option<String>,
    pub(crate) font_family: Option<String>,
    pub(crate) font_size_pt: Option<f32>,
    pub(crate) link: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct List {
    pub(crate) ordered: bool,
    pub(crate) start: u32,
    pub(crate) items: Vec<Vec<Block>>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct Table {
    pub(crate) rows: Vec<Vec<TableCell>>,
    pub(crate) width: Option<Width>,
    /// `border="0"`：无框表格，不画网格线。
    pub(crate) borderless: bool,
    /// `cellpadding` 属性（px），未写时按表格是否有框取默认值。
    pub(crate) cell_padding: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct TableCell {
    pub(crate) blocks: Vec<Block>,
    pub(crate) padding: Option<CellPadding>,
    pub(crate) vertical_align: Option<VerticalAlign>,
    pub(crate) width: Option<Width>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Image {
    pub(crate) source: ImageSource,
    pub(crate) alt: Option<String>,
    pub(crate) width: Option<u32>,
    pub(crate) height: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ImageSource {
    Data { mime: ImageMime, base64: String, bytes_len: usize },
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImageMime {
    Png,
    Jpeg,
}

impl ImageMime {
    /// 只核对文件头签名，与 HTML 声明的 MIME 是否一致；完整图片头与像素校验由
    /// `AccountProfile::validate_signature_image` 完成。
    pub(crate) fn matches_magic(self, bytes: &[u8]) -> bool {
        match self {
            ImageMime::Png => bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]),
            ImageMime::Jpeg => bytes.starts_with(&[0xff, 0xd8, 0xff]),
        }
    }
}

mod clipboard;
mod edit;
mod parse;
mod serialize;
mod view;

#[cfg(test)]
pub(crate) use edit::SignatureEdit;
pub(crate) use edit::{FormatState, CHINESE_FONT_SIZES};
pub(crate) use view::{layout_html_block, SignatureEditor, SignatureEditorEvent, SignaturePreview};

fn default_image_validator(bytes: &[u8]) -> Result<(), String> {
    waftmail_core::AccountProfile::validate_signature_image(bytes).map(|_| ())
}

impl SignatureDocument {
    pub(crate) fn from_html(html: &str) -> Result<Self, String> {
        parse::parse_html(html, &default_image_validator)
    }

    #[cfg(test)]
    pub(crate) fn from_html_validated(html: &str, validate_image: ImageValidator<'_>) -> Result<Self, String> {
        parse::parse_html(html, validate_image)
    }

    pub(crate) fn from_plain(text: &str) -> Self {
        serialize::from_plain(text)
    }

    pub(crate) fn html(&self) -> String {
        serialize::to_html(self)
    }

    pub(crate) fn text(&self) -> String {
        serialize::to_text(self)
    }
}
