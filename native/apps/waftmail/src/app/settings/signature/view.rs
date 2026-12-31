//! 设置里富文本签名编辑控件的绘制：固定工具栏、独立滚动编辑区、滚动条与右下角调高
//! 手柄、缺图提示、错误行，以及字体、字号、颜色、链接、图片、表格和“更多”弹出面板。

use gpui::{
    canvas, div, prelude::*, px, AnyElement, Context, CursorStyle, DispatchPhase, Div, FontWeight, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Rgba, SharedString, Stateful, Window,
};
use waftmail_rich_text::view::parse_css_color;

use super::super::WaftApp;
use super::{
    font_family_label, font_size_choices, font_size_label, image_actions_enabled, signature_box_height, signature_box_width,
    toolbar_layout, Action, Place, Popover, ToolbarItem, COLOR_SWATCHES, FONT_FAMILIES, MORE_EXTRA_ACTIONS, SIGNATURE_MORE_WIDTH,
    SIGNATURE_NOTICE_HEIGHT, SIGNATURE_TOOLBAR_GAP, SIGNATURE_TOOLBAR_HEIGHT, SIGNATURE_TOOLBAR_PAD,
};
use crate::app::title_tip::title;
use crate::i18n::Lang;
use crate::scrollbar::{scrollbar, Source, GUTTER};
use crate::signature::{Align, FormatState};
use crate::theme::{shadows, Theme};
use crate::widgets::icon;

/// 两个设置入口共用的签名编辑控件。`measuring` 只画一个同高的占位框，供设置页测量高度。
pub(crate) fn render_signature_control(
    app: &WaftApp,
    place: Place,
    measuring: bool,
    window: &Window,
    cx: &mut Context<WaftApp>,
) -> AnyElement {
    let t = app.theme();
    let p = app.settings_palette();
    let lang = app.lang;
    let Some(control) = app.signature_control(place) else { return div().into_any_element() };
    let (state, missing, focused) = {
        let editor = control.editor.read(cx);
        (editor.format_state(), editor.has_missing_image(), editor.is_focused(window))
    };
    let height = control.ui.height;
    let error = control.ui.error.clone();
    let popover = control.ui.popover;
    let resizing = control.ui.resize.is_some();
    if measuring {
        let box_height = signature_box_height(height, missing, error.is_some());
        return div().w_full().h(px(box_height)).rounded(px(8.)).border_1().border_color(t.border).bg(p.bg).into_any_element();
    }
    let editor = control.editor.clone();
    let scroll = control.scroll.clone();
    let max_offset = control.last_max_offset.clone();
    let box_width = signature_box_width(f32::from(window.viewport_size().width));
    let plan = toolbar_layout(box_width);

    let mut toolbar = div()
        .h(px(SIGNATURE_TOOLBAR_HEIGHT))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(SIGNATURE_TOOLBAR_GAP))
        .px(px(SIGNATURE_TOOLBAR_PAD))
        .border_b_1()
        .border_color(t.border_subtle);
    for item in &plan.visible {
        toolbar = toolbar.child(primary_button(place, *item, &state, t, lang, popover, cx));
    }
    toolbar = toolbar.child(more_button(place, popover == Some(Popover::More) || !plan.hidden.is_empty(), t, lang, cx).ml_auto());

    let mut viewport = div().relative().w_full().flex_none().h(px(height)).child(
        div()
            .id(SharedString::from(format!("sig-scroll-{}", place.key())))
            .absolute()
            .top_0()
            .left_0()
            .right(px(GUTTER))
            .bottom_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .child(
                div()
                    .w_full()
                    .pl(px(7.))
                    .pr(px(RESIZE_SIZE + 1.))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |app, event: &MouseDownEvent, window, cx| app.signature_context_menu(place, event, window, cx)),
                    )
                    .child(editor.clone()),
            ),
    );
    // 内容高度只在布局后由滚动句柄知道；最大偏移变化时刷新一帧，让滚动条及时出现或消失。
    let refresh_scroll = scroll.clone();
    viewport = viewport.child(
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let now = refresh_scroll.max_offset().y;
                if max_offset.get() != now {
                    max_offset.set(now);
                    window.refresh();
                }
            },
        )
        .absolute()
        .size_0(),
    );
    if let Some(bar) = scrollbar(t, Source::Div(&scroll), 0.) {
        viewport = viewport.child(bar);
    }
    viewport = viewport.child(resize_handle(place, t, lang, cx));

    let mut root = div()
        .relative()
        .w_full()
        .rounded(px(8.))
        .border_1()
        .border_color(if focused { t.accent } else { t.border })
        .bg(p.bg)
        .flex()
        .flex_col()
        .child(toolbar)
        .child(viewport);

    if missing {
        let fill = tool_button(t, SharedString::from(format!("sig-{}-fill-missing", place.key())), 56., 20., false, true, None)
            .child(div().min_w_0().truncate().child(lang.t("补图…")))
            .on_click(cx.listener(move |app, _, window, cx| app.signature_action(place, Action::FillMissingImage, window, cx)));
        root = root.child(
            div()
                .h(px(SIGNATURE_NOTICE_HEIGHT))
                .flex_none()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .px(px(8.))
                .border_t_1()
                .border_color(t.border_subtle)
                .child(div().min_w_0().truncate().text_size(px(12.)).text_color(t.ink_2).child(lang.t("有图片缺失，请重新选择图片")))
                .child(fill),
        );
    }
    if let Some(error) = &error {
        root = root.child(
            div()
                .h(px(SIGNATURE_NOTICE_HEIGHT))
                .flex_none()
                .flex()
                .items_center()
                .px(px(8.))
                .border_t_1()
                .border_color(t.border_subtle)
                .child(div().min_w_0().truncate().text_size(px(12.)).text_color(t.red).child(error.clone())),
        );
    }

    if let Some(kind) = popover {
        root = root.child(
            div()
                .absolute()
                .top(px(SIGNATURE_TOOLBAR_HEIGHT))
                .left_0()
                .right_0()
                .bottom_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, _, window, cx| app.signature_action(place, Action::ClosePopover, window, cx)),
                ),
        );
        root = root.child(popover_panel(app, control, kind, place, &state, &plan.hidden, cx));
    }

    if resizing {
        let me = app.me.clone();
        root = root.child(
            canvas(
                |_, _, _| {},
                move |_, _, window, _cx| {
                    window.set_window_cursor_style(CursorStyle::ResizeUpDown);
                    let moved = me.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture {
                            let _ = moved.update(cx, |app, cx| app.signature_resize_moved(place, event, window, cx));
                        }
                    });
                    let released = me.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            let _ = released.update(cx, |app, cx| app.signature_resize_ended(place, cx));
                        }
                    });
                },
            )
            .absolute()
            .size_0(),
        );
    }
    root.into_any_element()
}

fn tool_button(
    t: &'static Theme,
    id: SharedString,
    width: f32,
    height: f32,
    active: bool,
    enabled: bool,
    title_text: Option<String>,
) -> Stateful<Div> {
    let button = div()
        .id(id)
        .flex_none()
        .h(px(height))
        .w(px(width))
        .px(px(4.))
        .gap(px(2.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(12.))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .overflow_hidden()
        .text_color(if active { t.accent_text } else { t.ink_2 })
        .when(active, |d| d.bg(t.accent_soft))
        .when(enabled, |d| {
            d.cursor(CursorStyle::PointingHand).hover(move |s| s.bg(if active { t.accent_soft } else { t.wash }).text_color(t.ink))
        })
        .when(!enabled, |d| d.opacity(0.4));
    match title_text {
        Some(text) => title(button, text.into(), t),
        None => button,
    }
}

fn primary_button(
    place: Place,
    item: ToolbarItem,
    state: &FormatState,
    t: &'static Theme,
    lang: Lang,
    popover: Option<Popover>,
    cx: &mut Context<WaftApp>,
) -> Stateful<Div> {
    let id = SharedString::from(format!("sig-{}-{}", place.key(), item.key()));
    let action = item.action();
    let click = cx.listener(move |app, _, window, cx| app.signature_action(place, action, window, cx));
    match item {
        ToolbarItem::Font => tool_button(t, id, item.width(), 26., popover == Some(Popover::Font), true, Some(lang.t("字体")))
            .child(div().min_w_0().truncate().child(font_family_label(state.font_family.as_deref(), lang)))
            .child(icon("chevron-down", 10., t.ink_3))
            .on_click(click),
        ToolbarItem::Size => tool_button(t, id, item.width(), 26., popover == Some(Popover::Size), true, Some(lang.t("字号")))
            .child(div().min_w_0().truncate().child(font_size_label(state.font_size_pt, lang)))
            .child(icon("chevron-down", 10., t.ink_3))
            .on_click(click),
        ToolbarItem::Bold => tool_button(t, id, item.width(), 26., state.bold, true, Some(lang.t("粗体")))
            .font_weight(FontWeight::BOLD)
            .child("B")
            .on_click(click),
        ToolbarItem::Italic => tool_button(t, id, item.width(), 26., state.italic, true, Some(lang.t("斜体")))
            .italic()
            .child("I")
            .on_click(click),
        ToolbarItem::Underline => tool_button(t, id, item.width(), 26., state.underline, true, Some(lang.t("下划线")))
            .underline()
            .child("U")
            .on_click(click),
        ToolbarItem::Color => {
            let swatch = state.color.as_deref().and_then(parse_css_color).unwrap_or_else(|| gpui::Hsla::from(t.ink));
            let label = if state.color.is_none() { lang.t("自动") } else { lang.t("颜色") };
            tool_button(t, id, item.width(), 26., popover == Some(Popover::TextColor), true, Some(lang.t("文字颜色")))
                .child(div().flex_none().size(px(10.)).rounded(px(2.)).bg(swatch).border_1().border_color(t.border_strong))
                .child(div().min_w_0().truncate().child(label))
                .on_click(click)
        }
        ToolbarItem::AlignLeft | ToolbarItem::AlignCenter | ToolbarItem::AlignRight => {
            let align = match item {
                ToolbarItem::AlignLeft => Align::Left,
                ToolbarItem::AlignCenter => Align::Center,
                _ => Align::Right,
            };
            let title_text = match align {
                Align::Left => lang.t("左对齐"),
                Align::Center => lang.t("居中"),
                Align::Right => lang.t("右对齐"),
            };
            let active = state.align == align;
            tool_button(t, id, item.width(), 26., active, true, Some(title_text))
                .child(align_glyph(if active { t.accent_text } else { t.ink_2 }, align))
                .on_click(click)
        }
        ToolbarItem::Card => tool_button(t, id, item.width(), 26., false, true, Some(lang.t("名片")))
            .child(div().min_w_0().truncate().child(lang.t("名片")))
            .on_click(click),
        ToolbarItem::Image => tool_button(t, id, item.width(), 26., popover == Some(Popover::Image), true, Some(lang.t("图片")))
            .child(div().min_w_0().truncate().child(lang.t("图片")))
            .on_click(click),
        ToolbarItem::Link => tool_button(t, id, item.width(), 26., popover == Some(Popover::Link), true, Some(lang.t("链接")))
            .child(div().min_w_0().truncate().child(lang.t("链接")))
            .on_click(click),
    }
}

fn more_button(place: Place, active: bool, t: &'static Theme, lang: Lang, cx: &mut Context<WaftApp>) -> Stateful<Div> {
    let id = SharedString::from(format!("sig-{}-more", place.key()));
    tool_button(t, id, SIGNATURE_MORE_WIDTH, 26., active, true, Some(lang.t("更多")))
        .child(div().min_w_0().truncate().child(lang.t("更多")))
        .on_click(cx.listener(move |app, _, window, cx| app.signature_action(place, Action::Open(Popover::More), window, cx)))
}

fn align_glyph(color: Rgba, align: Align) -> Div {
    let bars = div().flex().flex_col().gap(px(2.)).w(px(12.)).child(
        div().h(px(1.5)).w(px(12.)).rounded(px(1.)).bg(color),
    );
    let bars = bars
        .child(div().h(px(1.5)).w(px(8.)).rounded(px(1.)).bg(color))
        .child(div().h(px(1.5)).w(px(10.)).rounded(px(1.)).bg(color));
    match align {
        Align::Left => bars.items_start(),
        Align::Center => bars.items_center(),
        Align::Right => bars.items_end(),
    }
}

// Keep the whole scrollbar track usable even when its thumb is at the bottom.
const RESIZE_RIGHT: f32 = GUTTER + 1.;
const RESIZE_SIZE: f32 = 16.;

#[cfg(test)]
#[test]
fn signature_resize_handle_keeps_the_scroll_thumb_reachable_at_the_bottom() {
    assert!(RESIZE_RIGHT >= GUTTER);
}

fn resize_handle(place: Place, t: &'static Theme, lang: Lang, cx: &mut Context<WaftApp>) -> Stateful<Div> {
    let handle = div()
        .id(SharedString::from(format!("sig-resize-{}", place.key())))
        .absolute()
        .right(px(RESIZE_RIGHT))
        .bottom(px(1.))
        .size(px(RESIZE_SIZE))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .cursor(CursorStyle::ResizeUpDown)
        .hover(move |s| s.bg(t.wash))
        .child(icon("chevrons-up-down", 12., t.ink_3))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |app, event: &MouseDownEvent, _window, cx| app.signature_resize_started(place, event, cx)),
        );
    title(handle, lang.t("拖动调整签名框高度").into(), t)
}

fn popover_key(kind: Popover) -> &'static str {
    match kind {
        Popover::Font => "font",
        Popover::Size => "size",
        Popover::TextColor => "text-color",
        Popover::BackgroundColor => "background-color",
        Popover::Link => "link",
        Popover::Image => "image",
        Popover::Table => "table",
        Popover::More => "more",
    }
}

fn menu_row(t: &'static Theme, id: SharedString, label: String, active: bool, enabled: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .h(px(26.))
        .px(px(8.))
        .rounded(px(6.))
        .text_size(px(12.))
        .line_height(px(16.))
        .whitespace_nowrap()
        .text_color(if active { t.accent_text } else { t.ink })
        .when(active, |d| d.bg(t.accent_soft))
        .when(enabled, |d| d.cursor(CursorStyle::PointingHand).hover(move |s| s.bg(t.wash)))
        .when(!enabled, |d| d.opacity(0.4))
        .child(div().min_w_0().truncate().child(label))
        .when(active, |d| d.child(icon("check", 12., t.accent_text)))
}

fn popover_panel(
    app: &WaftApp,
    control: &super::SignatureControl,
    kind: Popover,
    place: Place,
    state: &FormatState,
    hidden: &[ToolbarItem],
    cx: &mut Context<WaftApp>,
) -> Stateful<Div> {
    let t = app.theme();
    let lang = app.lang;
    let open = control.ui.popover;
    let height = control.ui.height;
    let missing = control.editor.read(cx).has_missing_image();
    let rid = |suffix: &str| SharedString::from(format!("sig-{}-{suffix}", place.key()));
    let list_height = (height - 6. - 16.).max(60.);
    let (replace_enabled, remove_enabled) = image_actions_enabled(state, missing);
    let mut items: Vec<AnyElement> = Vec::new();
    match kind {
        Popover::Font => {
            let action = Action::SetFont(None);
            items.push(
                menu_row(t, rid("font-default"), lang.t("默认"), state.font_family.is_none(), true)
                    .on_click(cx.listener(move |app, _, window, cx| app.signature_action(place, action, window, cx)))
                    .into_any_element(),
            );
            for (label, css) in FONT_FAMILIES {
                let active = state.font_family.as_deref().is_some_and(|family| family == *css || family.starts_with(&format!("{css},")));
                let text = if lang.is_cjk() { (*label).to_owned() } else { (*css).to_owned() };
                let action = Action::SetFont(Some(*css));
                items.push(
                    menu_row(t, rid(&format!("font-{css}")), text, active, true)
                        .on_click(cx.listener(move |app, _, window, cx| app.signature_action(place, action, window, cx)))
                        .into_any_element(),
                );
            }
        }
        Popover::Size => {
            for (pt, _) in font_size_choices() {
                let active = state.font_size_pt.is_some_and(|current| (current - pt).abs() < 0.01);
                let action = Action::SetSize(pt);
                items.push(
                    menu_row(t, rid(&format!("size-{pt}")), font_size_label(Some(pt), lang), active, true)
                        .on_click(cx.listener(move |app, _, window, cx| app.signature_action(place, action, window, cx)))
                        .into_any_element(),
                );
            }
        }
        Popover::TextColor | Popover::BackgroundColor => {
            let background = kind == Popover::BackgroundColor;
            let (auto_label, auto_action, current) = if background {
                (lang.t("无底色"), Action::AutoBackground, state.background.as_deref())
            } else {
                (lang.t("自动颜色"), Action::AutoTextColor, state.color.as_deref())
            };
            items.push(
                menu_row(t, rid("color-auto"), auto_label, current.is_none(), true)
                    .on_click(cx.listener(move |app, _, window, cx| app.signature_action(place, auto_action, window, cx)))
                    .into_any_element(),
            );
            let mut swatches = div().flex().flex_wrap().gap(px(4.)).py(px(2.));
            for (ix, color) in COLOR_SWATCHES.iter().enumerate() {
                let swatch = parse_css_color(*color).unwrap_or_else(|| gpui::Hsla::from(t.ink));
                let action = Action::SetColor(*color);
                swatches = swatches.child(
                    div()
                        .id(rid(&format!("swatch-{ix}")))
                        .size(px(18.))
                        .rounded(px(4.))
                        .bg(swatch)
                        .border_1()
                        .border_color(t.border_strong)
                        .cursor(CursorStyle::PointingHand)
                        .on_click(cx.listener(move |app, _, window, cx| app.signature_action(place, action, window, cx))),
                );
            }
            items.push(swatches.into_any_element());
            items.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(28.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(t.border)
                            .bg(t.paper)
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .child(control.color_input.clone()),
                    )
                    .child(
                        tool_button(t, rid("color-apply"), 44., 26., false, true, None)
                            .child(lang.t("应用"))
                            .on_click(cx.listener(move |app, _, window, cx| app.signature_action(place, Action::ApplyColor, window, cx))),
                    )
                    .into_any_element(),
            );
        }
        Popover::Link => {
            items.push(div().text_size(px(12.)).text_color(t.ink_3).child(lang.t("链接地址")).into_any_element());
            items.push(
                div()
                    .h(px(28.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.paper)
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .child(control.link_input.clone())
                    .into_any_element(),
            );
            let has_link = state.link.is_some();
            items.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        tool_button(t, rid("link-apply"), 44., 26., false, true, None)
                            .child(lang.t("应用"))
                            .on_click(cx.listener(move |app, _, window, cx| app.signature_action(place, Action::ApplyLink, window, cx))),
                    )
                    .child(
                        tool_button(t, rid("link-remove"), 60., 26., false, has_link, None)
                            .when(has_link, |d| {
                                d.on_click(cx.listener(move |app, _, window, cx| {
                                    app.signature_action(place, Action::RemoveLink, window, cx)
                                }))
                            })
                            .child(lang.t("取消链接")),
                    )
                    .into_any_element(),
            );
        }
        Popover::Image => {
            if state.at_image {
                items.push(div().text_size(px(12.)).text_color(t.ink_3).child(lang.t("等比缩放")).into_any_element());
                let mut row = div().flex().flex_wrap().gap(px(4.));
                for width in [120_u32, 240, 360] {
                    let label = lang.tf("{0} 像素", &[&width.to_string()]);
                    row = row.child(
                        tool_button(t, rid(&format!("scale-{width}")), 58., 26., false, true, None)
                            .child(label)
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.signature_action(place, Action::ScaleImage(width), window, cx)
                            })),
                    );
                }
                row = row.child(
                    tool_button(t, rid("fit-width"), 64., 26., false, true, None)
                        .child(lang.t("适应宽度"))
                        .on_click(cx.listener(move |app, _, window, cx| app.signature_action(place, Action::FitImage, window, cx))),
                );
                items.push(row.into_any_element());
            }
            let insert = Action::InsertImage;
            items.push(
                menu_row(t, rid("image-insert"), lang.t("插入图片…"), false, true)
                    .on_click(cx.listener(move |app, _, window, cx| app.signature_action(place, insert, window, cx)))
                    .into_any_element(),
            );
            items.push(
                menu_row(t, rid("image-replace"), lang.t("替换图片…"), false, replace_enabled)
                    .when(replace_enabled, |d| {
                        d.on_click(cx.listener(move |app, _, window, cx| {
                            app.signature_action(place, Action::ReplaceImage, window, cx)
                        }))
                    })
                    .into_any_element(),
            );
            items.push(
                menu_row(t, rid("image-remove"), lang.t("移除图片"), false, remove_enabled)
                    .when(remove_enabled, |d| {
                        d.on_click(cx.listener(move |app, _, window, cx| {
                            app.signature_action(place, Action::RemoveImage, window, cx)
                        }))
                    })
                    .into_any_element(),
            );
            if missing {
                items.push(
                    menu_row(t, rid("image-fill"), lang.t("补图…"), false, true)
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.signature_action(place, Action::FillMissingImage, window, cx)
                        }))
                        .into_any_element(),
                );
            }
        }
        Popover::Table => {
            for (rows, cols) in [(2_usize, 2_usize), (2, 3), (3, 2), (3, 3), (4, 3)] {
                let action = Action::InsertTable(rows, cols);
                items.push(
                    menu_row(t, rid(&format!("table-{rows}-{cols}")), format!("{rows} × {cols}"), false, true)
                        .on_click(cx.listener(move |app, _, window, cx| app.signature_action(place, action, window, cx)))
                        .into_any_element(),
                );
            }
            items.push(
                menu_row(t, rid("table-remove"), lang.t("移除表格"), false, state.in_table)
                    .when(state.in_table, |d| {
                        d.on_click(cx.listener(move |app, _, window, cx| {
                            app.signature_action(place, Action::RemoveTable, window, cx)
                        }))
                    })
                    .into_any_element(),
            );
        }
        Popover::More => {
            if !hidden.is_empty() {
                let mut row = div().flex().flex_wrap().gap(px(SIGNATURE_TOOLBAR_GAP));
                for item in hidden {
                    row = row.child(primary_button(place, *item, state, t, lang, open, cx));
                }
                items.push(row.into_any_element());
            }
            for (ix, action) in MORE_EXTRA_ACTIONS.iter().enumerate() {
                let action = *action;
                let (label, active, enabled) = match action {
                    Action::ToggleStrike => (lang.t("删除线"), state.strike, true),
                    Action::Open(Popover::BackgroundColor) => (lang.t("底色"), open == Some(Popover::BackgroundColor), true),
                    Action::BulletList => (lang.t("项目列表"), state.bullet_list, true),
                    Action::OrderedList => (lang.t("编号列表"), state.ordered_list, true),
                    Action::Open(Popover::Table) => (lang.t("插入表格"), open == Some(Popover::Table), true),
                    Action::RemoveTable => (lang.t("移除表格"), false, state.in_table),
                    Action::ClearFormatting => (lang.t("清除格式"), false, true),
                    Action::Undo => (lang.t("撤销"), false, state.can_undo),
                    Action::Redo => (lang.t("重做"), false, state.can_redo),
                    Action::Clear => (lang.t("清空"), false, true),
                    Action::InsertImage => (lang.t("插入图片…"), false, true),
                    Action::ReplaceImage => (lang.t("替换图片…"), false, replace_enabled),
                    Action::RemoveImage => (lang.t("移除图片"), false, remove_enabled),
                    _ => continue,
                };
                items.push(
                    menu_row(t, rid(&format!("more-{ix}")), label, active, enabled)
                        .when(enabled, |d| {
                            d.on_click(cx.listener(move |app, _, window, cx| {
                                app.signature_action(place, action, window, cx)
                            }))
                        })
                        .into_any_element(),
                );
            }
        }
    }
    let right = kind == Popover::More;
    let panel = div()
        .id(rid(&format!("popover-{}", popover_key(kind))))
        .absolute()
        .top(px(SIGNATURE_TOOLBAR_HEIGHT + 2.))
        .p(px(8.))
        .rounded(px(10.))
        .bg(if t.dark { t.surface_elevated } else { t.paper })
        .border_1()
        .border_color(t.border_strong)
        .shadow(shadows(&t.menu_shadow))
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .id(rid(&format!("popover-list-{}", popover_key(kind))))
                .max_h(px(list_height))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(items),
        );
    if right {
        panel.right(px(6.))
    } else {
        panel.left(px(6.))
    }
}
