use super::super::workspace::{
    clipboard_media::is_image_path,
    file_explorer::format_file_size,
    markdown_preview::{LoadedPreview, MdAlertKind, MdAlign, MdBlock, MdInline},
};
use super::{ButtonStyle, button, icon_button};
use crate::{
    ui::{AppView, icons::{Icon, icon}, theme::Theme},
    workspace::markdown_preview::load_file_preview,
};
use gpui::{
    AnyElement, BoxShadow, Context, FontStyle, FontWeight, HighlightStyle, Hsla, ObjectFit,
    StrikethroughStyle, StyledText, UnderlineStyle, Window, div, hsla, img, linear_color_stop,
    linear_gradient, point, prelude::*, px, relative, rgba,
};
use std::path::PathBuf;

pub(crate) struct FilePreviewState {
    pub path: PathBuf,
    pub base_dir: PathBuf,
    pub session_seq: Option<usize>,
    pub gallery: Vec<(Option<usize>, PathBuf)>,
    pub gallery_index: usize,
    pub show_raw_source: bool,
    pub content: Result<LoadedPreview, String>,
}

impl FilePreviewState {
    fn presentation(&self, t: Theme) -> (Icon, Hsla, String) {
        match &self.content {
            Ok(LoadedPreview::Image { width, height, size_bytes }) => (
                Icon::Image,
                t.violet,
                format!(
                    "{}×{} · {}",
                    width.map_or_else(|| "?".into(), |value| value.to_string()),
                    height.map_or_else(|| "?".into(), |value| value.to_string()),
                    format_file_size(*size_bytes),
                ),
            ),
            Ok(LoadedPreview::Markdown { size_bytes, .. }) => (
                Icon::FileText,
                t.info,
                format!("Markdown · {}", format_file_size(*size_bytes)),
            ),
            Ok(LoadedPreview::Text { language, size_bytes, .. }) => (
                Icon::FileCode,
                t.teal,
                format!(
                    "{} · {}",
                    language.as_deref().unwrap_or(crate::i18n::tr("文本")),
                    format_file_size(*size_bytes)
                ),
            ),
            Ok(LoadedPreview::Binary { size_bytes }) => (
                Icon::File,
                t.muted,
                format!("{} · {}", crate::i18n::tr("文件"), format_file_size(*size_bytes)),
            ),
            Err(_) => (Icon::File, t.muted, crate::i18n::tr("无法读取").into()),
        }
    }

    fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.to_string_lossy().into_owned())
    }
}

impl AppView {
    fn build_file_preview_state(
        path: PathBuf,
        session_seq: Option<usize>,
        gallery: Vec<(Option<usize>, PathBuf)>,
    ) -> FilePreviewState {
        let gallery_index = gallery
            .iter()
            .position(|(seq, item)| *seq == session_seq && *item == path)
            .unwrap_or(0);
        let base_dir = path
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        FilePreviewState {
            content: load_file_preview(&path),
            path,
            base_dir,
            session_seq,
            gallery,
            gallery_index,
            show_raw_source: false,
        }
    }

    pub(crate) fn open_file_preview(
        &mut self,
        path: PathBuf,
        session_seq: Option<usize>,
        gallery: Vec<(Option<usize>, PathBuf)>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.modal = Some(super::Modal::FilePreview(Box::new(
            Self::build_file_preview_state(path, session_seq, gallery),
        )));
        if let Some(window) = window {
            window.focus(&self.focus);
        } else {
            self.workspace.modal_focus_pending = true;
        }
        cx.notify();
    }

    pub(crate) fn open_inline_file_preview(
        &mut self,
        path: PathBuf,
        session_seq: Option<usize>,
        gallery: Vec<(Option<usize>, PathBuf)>,
        cx: &mut Context<Self>,
    ) {
        self.set_right_drawer(Some(crate::workspace::RightDrawerTab::Files), cx);
        self.workspace.inline_preview = Some(Self::build_file_preview_state(
            path,
            session_seq,
            gallery,
        ));
        self.restore_terminal_focus(cx);
        cx.notify();
    }

    fn insert_active_preview_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.active_file_preview() else {
            return;
        };
        let path = state.path.clone();
        self.insert_path_into_active_terminal(&path, true, cx);
        if matches!(self.modal, Some(super::Modal::FilePreview(_))) {
            self.close_modal(window, cx);
        } else {
            self.restore_terminal_focus(cx);
        }
    }

    pub(crate) fn open_related_file_preview(
        &mut self,
        path: PathBuf,
        session_seq: Option<usize>,
        gallery: Vec<(Option<usize>, PathBuf)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.modal, Some(super::Modal::FilePreview(_))) {
            self.open_file_preview(path, session_seq, gallery, Some(window), cx);
        } else {
            self.open_inline_file_preview(path, session_seq, gallery, cx);
        }
    }

    fn active_file_preview(&self) -> Option<&FilePreviewState> {
        match &self.modal {
            Some(super::Modal::FilePreview(state)) => Some(state),
            _ => self.workspace.inline_preview.as_ref(),
        }
    }

    fn active_file_preview_mut(&mut self) -> Option<&mut FilePreviewState> {
        match &mut self.modal {
            Some(super::Modal::FilePreview(state)) => Some(state),
            _ => self.workspace.inline_preview.as_mut(),
        }
    }

    pub(crate) fn step_active_file_preview_gallery(
        &mut self,
        step: isize,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.active_file_preview_mut() else {
            return;
        };
        if state.gallery.len() < 2 {
            return;
        }
        state.gallery_index = (state.gallery_index as isize + step)
            .rem_euclid(state.gallery.len() as isize) as usize;
        let (seq, path) = state.gallery[state.gallery_index].clone();
        state.session_seq = seq;
        state.base_dir = path
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        state.content = load_file_preview(&path);
        state.path = path;
        state.show_raw_source = false;
        cx.notify();
    }

    pub(crate) fn set_active_file_preview_raw_source(
        &mut self,
        raw: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(state) = self.active_file_preview_mut() {
            state.show_raw_source = raw;
            cx.notify();
        }
    }

    pub(crate) fn pop_out_inline_preview_to_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.workspace.inline_preview.take() else {
            return;
        };
        self.modal = Some(super::Modal::FilePreview(Box::new(state)));
        window.focus(&self.focus);
        cx.notify();
    }

    pub(crate) fn dock_modal_preview_to_drawer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.modal, Some(super::Modal::FilePreview(_))) {
            return;
        }
        let Some(super::Modal::FilePreview(state)) = self.modal.take() else {
            return;
        };
        self.set_right_drawer(Some(crate::workspace::RightDrawerTab::Files), cx);
        self.workspace.inline_preview = Some(*state);
        window.focus(&self.focus);
        self.restore_terminal_focus(cx);
        cx.notify();
    }

    pub(super) fn render_file_preview_shell(
        &self,
        state: &FilePreviewState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.t();
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) - 64.).clamp(480., 860.);
        let height = (f32::from(viewport.height) - 72.).clamp(380., 680.);
        let violet = t.violet;
        let (mark, tint, metadata) = state.presentation(t);
        let is_image_preview = matches!(state.content, Ok(LoadedPreview::Image { .. }));
        let (prev_tip, next_tip) = if is_image_preview {
            ("上一张", "下一张")
        } else {
            ("上一篇", "下一篇")
        };
        let file_name = state.file_name();
        let gallery_label = if state.gallery.is_empty() {
            String::new()
        } else {
            format!("{} / {}", state.gallery_index + 1, state.gallery.len())
        };

        let header_left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(crate::ui::icons::icon(mark, 15., tint))
            .when_some(state.session_seq, |element, seq| {
                element.child(
                    div()
                        .px(px(6.))
                        .py(px(1.))
                        .rounded(px(5.))
                        .bg(violet.opacity(0.16))
                        .text_color(violet)
                        .font_family("Cascadia Mono")
                        .text_size(px(10.5))
                        .child(format!("#{seq}")),
                )
            })
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text)
                    .child(file_name),
            )
            .child(
                div()
                    .max_w(px(144.))
                    .min_w_0()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(px(10.5))
                    .text_color(t.muted)
                    .font_family("Cascadia Mono")
                    .child(metadata),
            )
            .when(state.gallery.len() > 1, |element| {
                element.child(
                    div()
                        .h(px(24.))
                        .px(px(3.))
                        .rounded(px(6.))
                        .bg(t.input_bg)
                        .border_1()
                        .border_color(t.border_subtle)
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .child(
                            icon_button("preview-gallery-prev", crate::ui::icons::Icon::ChevronLeft, prev_tip, t)
                                .w(px(19.))
                                .h(px(19.))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.step_active_file_preview_gallery(-1, cx);
                                })),
                        )
                        .child(
                            div()
                                .px(px(5.))
                                .text_size(px(10.))
                                .font_family("Cascadia Mono")
                                .text_color(t.text_secondary)
                                .child(gallery_label),
                        )
                        .child(
                            icon_button("preview-gallery-next", crate::ui::icons::Icon::ChevronRight, next_tip, t)
                                .w(px(19.))
                                .h(px(19.))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.step_active_file_preview_gallery(1, cx);
                                })),
                        ),
                )
            });

        let actions: AnyElement = match &state.content {
            Ok(LoadedPreview::Image { .. }) => {
                let copy_image_path = state.path.clone();
                let copy_raw_path = state.path.clone();
                let insert_image_path = state.path.clone();
                let image_parent = state
                    .path
                    .parent()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("."));
                div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    button("preview-copy-image", "", ButtonStyle::Secondary, t)
                        .h(px(26.))
                        .px(px(8.))
                        .gap(px(4.))
                        .text_size(px(10.5))
                        .child(crate::ui::icons::icon(crate::ui::icons::Icon::Copy, 12., t.accent))
                        .child(crate::i18n::tr("复制图片"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.copy_image_file_async(copy_image_path.clone(), cx);
                        })),
                )
                .child(
                    button("preview-copy-image-path", "", ButtonStyle::Ghost, t)
                        .h(px(26.))
                        .px(px(7.))
                        .gap(px(4.))
                        .text_size(px(10.5))
                        .child(crate::ui::icons::icon(crate::ui::icons::Icon::Link, 12., t.muted))
                        .child(crate::i18n::tr("复制路径"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                copy_raw_path.to_string_lossy().into_owned(),
                            ));
                            this.message(Ok("已复制图片路径".into()), cx);
                        })),
                )
                .child(
                    button("preview-insert-image", "", ButtonStyle::Ghost, t)
                        .h(px(26.))
                        .px(px(7.))
                        .gap(px(4.))
                        .text_size(px(10.5))
                        .child(crate::ui::icons::icon(crate::ui::icons::Icon::Terminal, 12., t.muted))
                        .child(crate::i18n::tr("插入终端"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.insert_path_into_active_terminal(&insert_image_path, true, cx);
                            this.close_modal(window, cx);
                        })),
                )
                .child(
                    button("preview-open-location", "", ButtonStyle::Ghost, t)
                        .h(px(26.))
                        .px(px(7.))
                        .gap(px(4.))
                        .text_size(px(10.5))
                        .child(crate::ui::icons::icon(crate::ui::icons::Icon::FolderSearch, 12., t.muted))
                        .child(crate::i18n::tr("打开位置"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_explorer(image_parent.clone(), cx);
                        })),
                )
                .into_any_element()
            },
            Ok(LoadedPreview::Markdown { raw, .. }) => {
                let raw = raw.clone();
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div()
                            .h(px(25.))
                            .p(px(2.))
                            .rounded(px(7.))
                            .bg(t.input_bg)
                            .border_1()
                            .border_color(t.border_subtle)
                            .flex()
                            .items_center()
                            .child(segment("preview-md-rendered", "预览", !state.show_raw_source, t, cx.listener(|this, _, _, cx| {
                                this.set_active_file_preview_raw_source(false, cx);
                            })))
                            .child(segment("preview-md-source", "源码", state.show_raw_source, t, cx.listener(|this, _, _, cx| {
                                this.set_active_file_preview_raw_source(true, cx);
                            }))),
                    )
                    .child(
                        button("preview-copy-text", "", ButtonStyle::Ghost, t)
                            .h(px(26.))
                            .px(px(7.))
                            .gap(px(4.))
                            .text_size(px(10.5))
                            .child(crate::ui::icons::icon(crate::ui::icons::Icon::Copy, 12., t.muted))
                            .child(crate::i18n::tr("复制全文"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(raw.clone()));
                                this.message(Ok("已复制全文".into()), cx);
                            })),
                    )
                    .child(path_insert_button("preview-insert-markdown", &state.path, true, t, cx))
                    .child(external_open_button("preview-open-markdown", &state.path, "外部打开", t, cx))
                    .into_any_element()
            }
            Ok(LoadedPreview::Text { raw, .. }) => {
                let raw = raw.clone();
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .child(
                        button("preview-copy-text", "", ButtonStyle::Ghost, t)
                            .h(px(26.))
                            .px(px(7.))
                            .gap(px(4.))
                            .text_size(px(10.5))
                            .child(crate::ui::icons::icon(crate::ui::icons::Icon::Copy, 12., t.muted))
                            .child(crate::i18n::tr("复制全文"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(raw.clone()));
                                this.message(Ok("已复制全文".into()), cx);
                            })),
                    )
                    .child(path_insert_button("preview-insert-text", &state.path, true, t, cx))
                    .child(external_open_button("preview-open-text", &state.path, "外部打开", t, cx))
                    .into_any_element()
            }
            Ok(LoadedPreview::Binary { .. }) => div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(external_open_button(
                    "preview-open-binary",
                    &state.path,
                    "使用系统默认程序打开",
                    t,
                    cx,
                ))
                .child(open_location_button("preview-open-location-binary", &state.path, t, cx))
                .into_any_element(),
            Err(_) => div().into_any_element(),
        };

        let header_top = if t.is_dark {
            t.surface_hover.opacity(0.45)
        } else {
            t.surface_hover.opacity(0.45)
        };
        let body: AnyElement = match &state.content {
            Err(error) => div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .child(info_card("无法预览此文件", error, t))
                .into_any_element(),
            Ok(LoadedPreview::Image { .. }) => div()
                .flex_1()
                .min_h_0()
                .p(px(18.))
                .bg(t.stage.opacity(if t.is_dark { 0.55 } else { 0.35 }))
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .child(
                    img(state.path.clone())
                        .max_w_full()
                        .max_h_full()
                        .object_fit(ObjectFit::Contain)
                        .rounded(px(8.)),
                )
                .into_any_element(),
            Ok(LoadedPreview::Markdown {
                raw, truncated, ..
            }) if state.show_raw_source => self.render_code_view(
                raw,
                Some("Markdown"),
                *truncated,
                "md-source-scroll",
                t,
            )
            .into_any_element(),
            Ok(LoadedPreview::Markdown {
                blocks,
                truncated,
                ..
            }) => {
                let mut rendered = self.render_markdown_blocks(blocks, &state.base_dir, cx);
                if *truncated {
                    rendered.insert(0, truncation_notice(t));
                }
                div()
                    .id("md-preview-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(28.))
                    .py(px(22.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .children(rendered)
                    .into_any_element()
            }
            Ok(LoadedPreview::Text {
                raw,
                language,
                truncated,
                ..
            }) => self.render_code_view(
                raw,
                language.as_deref(),
                *truncated,
                "text-preview-scroll",
                t,
            )
            .into_any_element(),
            Ok(LoadedPreview::Binary { size_bytes }) => div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .child(info_card(
                    "此文件不适合内置预览",
                    &format!(
                        "{}{}",
                        crate::i18n::tr("文件大小："),
                        format_file_size(*size_bytes)
                    ),
                    t,
                ))
                .into_any_element(),
        };

        div()
            .id("file-preview-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(if t.is_dark { 0x00000088 } else { 0x0f172a45 }))
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_modal(window, cx);
            }))
            .child(
                div()
                    .id("file-preview-panel")
                    .w(px(width))
                    .h(px(height))
                    .rounded(px(13.))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.border_strong)
                    .shadow(vec![
                        BoxShadow {
                            color: hsla(0., 0., 0., if t.is_dark { 0.35 } else { 0.16 }),
                            offset: point(px(0.), px(16.)),
                            blur_radius: px(42.),
                            spread_radius: px(-7.),
                        },
                        BoxShadow {
                            color: t.accent.opacity(0.08),
                            offset: point(px(0.), px(1.)),
                            blur_radius: px(5.),
                            spread_radius: px(0.),
                        },
                    ])
                    .occlude()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
                    .child(
                        div()
                            .h(px(46.))
                            .flex_shrink_0()
                            .px(px(12.))
                            .bg(linear_gradient(
                                180.,
                                linear_color_stop(header_top, 0.),
                                linear_color_stop(t.pane_header, 1.),
                            ))
                            .border_b_1()
                            .border_color(t.border_subtle)
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(header_left)
                            .child(actions)
                            .child(
                                icon_button("modal-preview-dock", Icon::Minimize, "收回右侧栏边看边聊", t)
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded(px(6.))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.dock_modal_preview_to_drawer(window, cx);
                                    })),
                            )
                            .child(
                                icon_button("close-file-preview", crate::ui::icons::Icon::X, "关闭预览 (Esc)", t)
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded(px(6.))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close_modal(window, cx);
                                    })),
                            ),
                    )
                    .child(body),
            )
            .into_any_element()
    }

    pub(crate) fn render_inline_preview_drawer(
        &self,
        drawer_w: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.workspace.inline_preview.as_ref()?;
        let violet = t.violet;
        let (mark, tint, metadata) = state.presentation(t);
        let is_image_preview = matches!(state.content, Ok(LoadedPreview::Image { .. }));
        let (prev_tip, next_tip) = if is_image_preview {
            ("上一张", "下一张")
        } else {
            ("上一篇", "下一篇")
        };
        let file_name = state.file_name();
        let gallery_label = if state.gallery.is_empty() {
            String::new()
        } else {
            format!("{} / {}", state.gallery_index + 1, state.gallery.len())
        };
        let header_top = if t.is_dark {
            t.surface.opacity(0.92)
        } else {
            t.surface
        };

        let row1_left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(7.))
            .child(
                div()
                    .id("inline-preview-back")
                    .h(px(25.))
                    .px(px(7.5))
                    .rounded(px(6.))
                    .bg(t.input_bg)
                    .border_1()
                    .border_color(t.border_subtle)
                    .hover(|s| s.bg(t.surface_hover).border_color(t.border_strong))
                    .cursor_pointer()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .child(icon(Icon::ChevronLeft, 12., t.text_secondary))
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_secondary)
                            .child(crate::i18n::tr("返回")),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.workspace.inline_preview = None;
                        this.restore_terminal_focus(cx);
                        cx.notify();
                    })),
            )
            .child(icon(mark, 14., tint))
            .when_some(state.session_seq, |el, seq| {
                el.child(
                    div()
                        .px(px(5.))
                        .py(px(0.5))
                        .rounded(px(4.))
                        .bg(violet.opacity(0.16))
                        .text_color(violet)
                        .font_family("Cascadia Mono")
                        .text_size(px(9.5))
                        .flex_shrink_0()
                        .child(format!("#{seq}")),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text)
                    .child(file_name),
            );

        let row1_right = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(3.))
            .when(state.gallery.len() > 1, |el| {
                el.child(
                    div()
                        .h(px(23.))
                        .px(px(2.5))
                        .rounded(px(6.))
                        .bg(t.input_bg)
                        .border_1()
                        .border_color(t.border_subtle)
                        .flex()
                        .items_center()
                        .gap(px(1.5))
                        .child(
                            icon_button("inline-gallery-prev", Icon::ChevronLeft, prev_tip, t)
                                .w(px(18.))
                                .h(px(18.))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.step_active_file_preview_gallery(-1, cx);
                                })),
                        )
                        .child(
                            div()
                                .px(px(4.))
                                .text_size(px(9.5))
                                .font_family("Cascadia Mono")
                                .text_color(t.text_secondary)
                                .child(gallery_label),
                        )
                        .child(
                            icon_button("inline-gallery-next", Icon::ChevronRight, next_tip, t)
                                .w(px(18.))
                                .h(px(18.))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.step_active_file_preview_gallery(1, cx);
                                })),
                        ),
                )
            })
            .child(
                icon_button("inline-preview-popout", Icon::Maximize, "在大窗口中展开预览", t)
                    .w(px(23.))
                    .h(px(23.))
                    .rounded(px(6.))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.pop_out_inline_preview_to_modal(window, cx);
                    })),
            )
            .child(
                icon_button("close-inline-preview-drawer", Icon::X, "收起右侧面板", t)
                    .w(px(23.))
                    .h(px(23.))
                    .rounded(px(6.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_right_drawer(None, cx);
                    })),
            );

        let sub_actions: AnyElement = match &state.content {
            Ok(LoadedPreview::Image { .. }) => {
                let copy_img_path = state.path.clone();
                let copy_raw_path = state.path.clone();
                let folder = state
                    .path
                    .parent()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("."));
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .child(
                        button("inline-copy-image", "", ButtonStyle::Secondary, t)
                            .h(px(22.))
                            .px(px(7.))
                            .gap(px(4.))
                            .text_size(px(10.))
                            .child(icon(Icon::Copy, 11., t.accent))
                            .child(crate::i18n::tr("复制图片"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_image_file_async(copy_img_path.clone(), cx);
                            })),
                    )
                    .child(
                        icon_button("inline-copy-img-path", Icon::Link, "复制路径", t)
                            .w(px(22.))
                            .h(px(22.))
                            .rounded(px(5.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    copy_raw_path.to_string_lossy().into_owned(),
                                ));
                                this.message(Ok("已复制图片路径".into()), cx);
                            })),
                    )
                    .child(
                        icon_button("inline-insert-img", Icon::Terminal, "插入路径到当前终端", t)
                            .w(px(22.))
                            .h(px(22.))
                            .rounded(px(5.))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.insert_active_preview_path(window, cx);
                            })),
                    )
                    .child(
                        icon_button("inline-open-img-loc", Icon::FolderSearch, "打开所在目录", t)
                            .w(px(22.))
                            .h(px(22.))
                            .rounded(px(5.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_explorer(folder.clone(), cx);
                            })),
                    )
                    .into_any_element()
            }
            Ok(LoadedPreview::Markdown { raw, .. }) => {
                let raw = raw.clone();
                let open_path = state.path.clone();
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .child(
                        div()
                            .h(px(23.))
                            .p(px(1.5))
                            .rounded(px(6.))
                            .bg(t.input_bg)
                            .border_1()
                            .border_color(t.border_subtle)
                            .flex()
                            .items_center()
                            .child(segment(
                                "inline-md-rendered",
                                "预览",
                                !state.show_raw_source,
                                t,
                                cx.listener(|this, _, _, cx| {
                                    this.set_active_file_preview_raw_source(false, cx);
                                }),
                            ))
                            .child(segment(
                                "inline-md-source",
                                "源码",
                                state.show_raw_source,
                                t,
                                cx.listener(|this, _, _, cx| {
                                    this.set_active_file_preview_raw_source(true, cx);
                                }),
                            )),
                    )
                    .child(
                        button("inline-copy-md", "", ButtonStyle::Ghost, t)
                            .h(px(22.))
                            .px(px(6.))
                            .gap(px(3.5))
                            .text_size(px(10.))
                            .child(icon(Icon::Copy, 11., t.muted))
                            .child(crate::i18n::tr("复制"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(raw.clone()));
                                this.message(Ok("已复制全文".into()), cx);
                            })),
                    )
                    .child(
                        button("inline-insert-md", "", ButtonStyle::Ghost, t)
                            .h(px(22.))
                            .px(px(6.))
                            .gap(px(3.5))
                            .text_size(px(10.))
                            .child(icon(Icon::Terminal, 11., t.accent))
                            .child(crate::i18n::tr("@插入"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.insert_active_preview_path(window, cx);
                            })),
                    )
                    .child(
                        icon_button("inline-open-md-ext", Icon::ExternalLink, "使用系统默认程序打开", t)
                            .w(px(22.))
                            .h(px(22.))
                            .rounded(px(5.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let result = open_with_default_app(&open_path);
                                this.message(result.map(|()| "已使用系统默认程序打开".into()), cx);
                            })),
                    )
                    .into_any_element()
            }
            Ok(LoadedPreview::Text { raw, .. }) => {
                let raw = raw.clone();
                let open_path = state.path.clone();
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .child(
                        button("inline-copy-text", "", ButtonStyle::Ghost, t)
                            .h(px(22.))
                            .px(px(6.))
                            .gap(px(3.5))
                            .text_size(px(10.))
                            .child(icon(Icon::Copy, 11., t.muted))
                            .child(crate::i18n::tr("复制"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(raw.clone()));
                                this.message(Ok("已复制全文".into()), cx);
                            })),
                    )
                    .child(
                        button("inline-insert-text", "", ButtonStyle::Ghost, t)
                            .h(px(22.))
                            .px(px(6.))
                            .gap(px(3.5))
                            .text_size(px(10.))
                            .child(icon(Icon::Terminal, 11., t.accent))
                            .child(crate::i18n::tr("@插入"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.insert_active_preview_path(window, cx);
                            })),
                    )
                    .child(
                        icon_button("inline-open-text-ext", Icon::ExternalLink, "使用系统默认程序打开", t)
                            .w(px(22.))
                            .h(px(22.))
                            .rounded(px(5.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let result = open_with_default_app(&open_path);
                                this.message(result.map(|()| "已使用系统默认程序打开".into()), cx);
                            })),
                    )
                    .into_any_element()
            }
            Ok(LoadedPreview::Binary { .. }) => {
                let open_path = state.path.clone();
                let folder = state
                    .path
                    .parent()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("."));
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .child(
                        button("inline-open-bin-ext", "外部打开", ButtonStyle::Secondary, t)
                            .h(px(22.))
                            .px(px(7.))
                            .text_size(px(10.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let result = open_with_default_app(&open_path);
                                this.message(result.map(|()| "已使用系统默认程序打开".into()), cx);
                            })),
                    )
                    .child(
                        icon_button("inline-open-bin-loc", Icon::FolderSearch, "打开所在目录", t)
                            .w(px(22.))
                            .h(px(22.))
                            .rounded(px(5.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_explorer(folder.clone(), cx);
                            })),
                    )
                    .into_any_element()
            }
            Err(_) => div().into_any_element(),
        };

        let body: AnyElement = match &state.content {
            Err(error) => div()
                .flex_1()
                .min_h_0()
                .p(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .child(info_card("无法预览此文件", error, t))
                .into_any_element(),
            Ok(LoadedPreview::Image { .. }) => div()
                .flex_1()
                .min_h_0()
                .p(px(14.))
                .bg(t.stage.opacity(if t.is_dark { 0.55 } else { 0.35 }))
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .child(
                    img(state.path.clone())
                        .max_w_full()
                        .max_h_full()
                        .object_fit(ObjectFit::Contain)
                        .rounded(px(8.)),
                )
                .into_any_element(),
            Ok(LoadedPreview::Markdown { raw, truncated, .. }) if state.show_raw_source => {
                self.render_code_view(raw, Some("Markdown"), *truncated, "inline-md-source-scroll", t)
                    .into_any_element()
            }
            Ok(LoadedPreview::Markdown {
                blocks, truncated, ..
            }) => {
                let mut rendered = self.render_markdown_blocks(blocks, &state.base_dir, cx);
                if *truncated {
                    rendered.insert(0, truncation_notice(t));
                }
                div()
                    .id("inline-md-preview-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(18.))
                    .py(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(11.))
                    .children(rendered)
                    .into_any_element()
            }
            Ok(LoadedPreview::Text {
                raw,
                language,
                truncated,
                ..
            }) => self
                .render_code_view(raw, language.as_deref(), *truncated, "inline-text-preview-scroll", t)
                .into_any_element(),
            Ok(LoadedPreview::Binary { size_bytes }) => div()
                .flex_1()
                .min_h_0()
                .p(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .child(info_card(
                    "此文件不适合内置预览",
                    &format!(
                        "{}{}",
                        crate::i18n::tr("文件大小："),
                        format_file_size(*size_bytes)
                    ),
                    t,
                ))
                .into_any_element(),
        };

        Some(
            div()
                .id("inline-preview-drawer")
                .w(px(drawer_w))
                .h_full()
                .flex_shrink_0()
                .rounded(px(12.))
                .bg(t.surface)
                .border_1()
                .border_color(t.border)
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(42.))
                        .flex_shrink_0()
                        .px(px(10.))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(header_top, 0.),
                            linear_color_stop(t.pane_header, 1.),
                        ))
                        .border_b_1()
                        .border_color(t.border_subtle.opacity(0.95))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.))
                        .child(row1_left)
                        .child(row1_right),
                )
                .child(
                    div()
                        .h(px(32.))
                        .flex_shrink_0()
                        .px(px(10.))
                        .bg(t.pane_header.opacity(0.45))
                        .border_b_1()
                        .border_color(t.border_subtle)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_size(px(10.))
                                .font_family("Cascadia Mono")
                                .text_color(t.muted)
                                .child(metadata),
                        )
                        .child(sub_actions),
                )
                .child(body)
                .into_any_element(),
        )
    }

    fn render_code_view(
        &self,
        raw: &str,
        language: Option<&str>,
        truncated: bool,
        id: &'static str,
        t: crate::ui::theme::Theme,
    ) -> gpui::Stateful<gpui::Div> {
        let mut lines: Vec<AnyElement> = Vec::new();
        if truncated {
            lines.push(truncation_notice(t));
        }
        if let Some(language) = language {
            lines.push(
                div()
                    .mb(px(6.))
                    .text_size(px(10.))
                    .text_color(t.muted)
                    .font_family("Cascadia Mono")
                    .child(language.to_owned())
                    .into_any_element(),
            );
        }
        let line_count = raw.split('\n').count().max(1);
        let digits = line_count.to_string().len().max(3);
        let gutter_w = (digits as f32 * 8. + 14.).max(38.);
        lines.extend(raw.split('\n').enumerate().map(|(index, line)| {
            div()
                .id((id, index))
                .flex()
                .items_start()
                .text_size(px(12.))
                .font_family("Cascadia Mono")
                .line_height(relative(1.55))
                .child(
                    div()
                        .w(px(gutter_w))
                        .flex_shrink_0()
                        .pr(px(10.))
                        .text_right()
                        .text_size(px(11.5))
                        .text_color(t.muted.opacity(0.62))
                        .child((index + 1).to_string()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .text_color(t.text)
                        .child(line.to_owned()),
                )
                .into_any_element()
        }));
        div()
            .id(id)
            .flex_1()
            .min_h_0()
            .overflow_scroll()
            .bg(t.input_bg)
            .px(px(14.))
            .py(px(12.))
            .flex()
            .flex_col()
            .children(lines)
    }

    fn render_markdown_blocks(
        &self,
        blocks: &[MdBlock],
        base_dir: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let t = self.t();
        let sky = t.info;
        blocks
            .iter()
            .enumerate()
            .map(|(block_index, block)| match block {
                MdBlock::Frontmatter(fields) => {
                    let pills = fields.iter().map(|(key, value)| {
                        div()
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(6.))
                            .bg(t.input_bg)
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .text_size(px(10.5))
                            .child(div().text_color(t.muted).child(key.clone()))
                            .child(div().text_color(t.text_secondary).child(value.clone()))
                    });
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .children(pills)
                        .into_any_element()
                }
                MdBlock::Heading { level, spans } => {
                    let (size, weight, color) = match level {
                        1 => (20., FontWeight::BOLD, t.text),
                        2 => (16.5, FontWeight::SEMIBOLD, t.text),
                        3 => (14.5, FontWeight::SEMIBOLD, t.text),
                        _ => (13., FontWeight::SEMIBOLD, t.text_secondary),
                    };
                    div()
                        .pb(px(if *level <= 2 { 5. } else { 0. }))
                        .when(*level == 1, |element| {
                            element.border_b_1().border_color(t.border_subtle)
                        })
                        .when(*level == 2, |element| {
                            element.pt(px(4.)).border_b_1().border_color(t.border_subtle)
                        })
                        .text_size(px(size))
                        .font_weight(weight)
                        .text_color(color)
                        .child(inline_spans(spans, t, sky))
                        .into_any_element()
                }
                MdBlock::Paragraph(spans) => {
                    let links = spans
                        .iter()
                        .filter_map(|span| match span {
                            MdInline::Link { text, url } => Some((text.clone(), url.clone())),
                            _ => None,
                        })
                        .collect::<Vec<_>>();
                    let has_links = !links.is_empty();
                    let images = spans
                        .iter()
                        .filter_map(|span| match span {
                            MdInline::Image { alt, url } => Some((alt.clone(), url.clone())),
                            _ => None,
                        })
                        .collect::<Vec<_>>();
                    let has_images = !images.is_empty();
                    let base_dir = base_dir.to_path_buf();
                    let image_base_dir = base_dir.clone();
                    let link_chips = links.into_iter().enumerate().map(|(link_index, (label, url))| {
                        let target = base_dir.join(&url);
                        div()
                            .id(("md-link", block_index * 1_000_000 + link_index))
                            .px(px(7.))
                            .py(px(3.))
                            .rounded(px(5.))
                            .bg(sky.opacity(0.09))
                            .text_size(px(10.5))
                            .text_color(sky)
                            .cursor_pointer()
                            .child(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if url.starts_with("https://") || url.starts_with("http://") {
                                    let result = open_with_default_app(std::path::Path::new(&url));
                                    this.message(
                                        result.map(|()| {
                                            format!("{} {url}", crate::i18n::tr("已打开链接"))
                                        }),
                                        cx,
                                    );
                                } else if url.starts_with('#') {
                                    this.message(
                                        Ok(crate::i18n::tr("文档内锚点暂不支持自动跳转").into()),
                                        cx,
                                    );
                                } else if target.is_file() {
                                    this.open_related_file_preview(target.clone(), None, Vec::new(), window, cx);
                                } else {
                                    this.message(
                                        Err(format!(
                                            "{}{}",
                                            crate::i18n::tr("链接目标不存在："),
                                            target.display()
                                        )),
                                        cx,
                                    );
                                }
                            }))
                    });
                    let image_previews = images.into_iter().enumerate().map(|(image_index, (alt, url))| {
                        let path = image_base_dir.join(url);
                        if path.is_file() && is_image_path(&path) {
                            let open_path = path.clone();
                            div()
                                .id(("md-inline-image", block_index * 1_000_000 + image_index))
                                .max_w_full()
                                .cursor_pointer()
                                .child(
                                    img(path)
                                        .max_w_full()
                                        .max_h(px(240.))
                                        .object_fit(ObjectFit::Contain)
                                        .rounded(px(7.)),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_related_file_preview(open_path.clone(), None, Vec::new(), window, cx);
                                }))
                                .into_any_element()
                        } else {
                            div()
                                .text_size(px(10.5))
                                .text_color(t.muted)
                                .child(format!(
                                    "{}{alt}",
                                    crate::i18n::tr("图片预览不可用：")
                                ))
                                .into_any_element()
                        }
                    });
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .text_size(px(13.))
                        .line_height(relative(1.65))
                        .text_color(t.text)
                        .child(inline_spans(spans, t, sky))
                        .when(has_links, |element| {
                            element.child(div().flex().flex_wrap().gap(px(5.)).children(link_chips))
                        })
                        .when(has_images, |element| {
                            element.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(7.))
                                    .children(image_previews),
                            )
                        })
                        .into_any_element()
                }
                MdBlock::CodeBlock { lang, code } => {
                    let code_copy = code.clone();
                    div()
                        .rounded(px(9.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(t.border_subtle)
                        .bg(t.input_bg)
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .h(px(28.))
                                .flex_shrink_0()
                                .px(px(10.))
                                .bg(t.pane_header)
                                .border_b_1()
                                .border_color(t.border_subtle)
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(px(10.))
                                .font_family("Cascadia Mono")
                                .text_color(t.muted)
                                .child(lang.clone().unwrap_or_else(|| "text".into()))
                                .child(
                                    button(format!("md-code-copy-{block_index}"), "", ButtonStyle::Ghost, t)
                                        .h(px(22.))
                                        .px(px(6.))
                                        .gap(px(4.))
                                        .text_size(px(10.))
                                        .child(crate::ui::icons::icon(crate::ui::icons::Icon::Copy, 11., t.muted))
                                        .child(crate::i18n::tr("复制"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(code_copy.clone()));
                                            this.message(Ok("已复制代码".into()), cx);
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .id(("md-code-body", block_index))
                                .overflow_x_scroll()
                                .p(px(12.))
                                .font_family("Cascadia Mono")
                                .text_size(px(12.))
                                .line_height(relative(1.55))
                                .text_color(t.text)
                                .child(code.clone()),
                        )
                        .into_any_element()
                }
                MdBlock::Quote { alert, lines } => {
                    let (tint, alert_header): (Hsla, Option<(crate::ui::icons::Icon, &'static str)>) = match alert {
                        Some(MdAlertKind::Note) => (t.info, Some((crate::ui::icons::Icon::FileText, "说明 · NOTE"))),
                        Some(MdAlertKind::Tip) => (t.tip, Some((crate::ui::icons::Icon::Zap, "技巧 · TIP"))),
                        Some(MdAlertKind::Important) => (t.violet, Some((crate::ui::icons::Icon::Zap, "重要 · IMPORTANT"))),
                        Some(MdAlertKind::Warning) => (t.amber, Some((crate::ui::icons::Icon::AlertTriangle, "注意 · WARNING"))),
                        Some(MdAlertKind::Caution) => (t.danger, Some((crate::ui::icons::Icon::AlertTriangle, "警示 · CAUTION"))),
                        None => (t.border_strong, None),
                    };
                    let rendered = lines.iter().map(|spans| {
                        div()
                            .text_size(px(12.5))
                            .line_height(relative(1.55))
                            .text_color(t.text_secondary)
                            .child(inline_spans(spans, t, sky))
                    });
                    div()
                        .rounded(px(8.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(tint.opacity(0.28))
                        .bg(tint.opacity(0.08))
                        .flex()
                        .child(div().w(px(3.)).flex_shrink_0().bg(tint))
                        .child(
                            div()
                                .flex_1()
                                .px(px(12.))
                                .py(px(9.))
                                .flex()
                                .flex_col()
                                .gap(px(5.))
                                .when_some(alert_header, |col, (mark, title)| {
                                    col.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.))
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(tint)
                                            .child(crate::ui::icons::icon(mark, 12.5, tint))
                                            .child(crate::i18n::tr(title)),
                                    )
                                })
                                .children(rendered),
                        )
                        .into_any_element()
                }
                MdBlock::List {
                    ordered,
                    start,
                    items,
                } => {
                    let mut levels: Vec<(usize, bool, usize)> = Vec::new();
                    let rendered = items
                        .iter()
                        .enumerate()
                        .map(|(item_index, item)| {
                            while levels.last().is_some_and(|level| level.0 > item.indent) {
                                levels.pop();
                            }
                            let item_ordered = if item_index == 0 { *ordered } else { item.ordered };
                            let item_start = if item_index == 0 { *start } else { item.start };
                            let current_num = if let Some(top) = levels.last_mut() {
                                if top.0 == item.indent {
                                    if top.1 == item_ordered {
                                        top.2 = top.2.saturating_add(1);
                                        top.2
                                    } else {
                                        top.1 = item_ordered;
                                        top.2 = item_start;
                                        top.2
                                    }
                                } else {
                                    levels.push((item.indent, item_ordered, item_start));
                                    item_start
                                }
                            } else {
                                levels.push((item.indent, item_ordered, item_start));
                                item_start
                            };
                            let depth = levels.len().saturating_sub(1).min(5);
                            let marker = if item_ordered {
                                format!("{current_num}.")
                            } else {
                                match depth {
                                    0 => "•".into(),
                                    1 => "◦".into(),
                                    _ => "▪".into(),
                                }
                            };
                            div()
                                .pl(px(depth as f32 * 16.))
                                .flex()
                                .items_start()
                                .gap(px(7.))
                                .text_size(px(12.5))
                                .text_color(t.text)
                                .child(match item.checked {
                                    Some(true) => div()
                                        .w(px(14.))
                                        .h(px(14.))
                                        .mt(px(2.))
                                        .rounded(px(4.))
                                        .bg(t.accent.opacity(0.18))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(crate::ui::icons::icon(crate::ui::icons::Icon::Check, 10., t.accent)),
                                    Some(false) => div()
                                        .w(px(14.))
                                        .h(px(14.))
                                        .mt(px(2.))
                                        .rounded(px(4.))
                                        .bg(t.input_bg)
                                        .border_1()
                                        .border_color(t.border_strong),
                                    None => div()
                                        .w(px(20.))
                                        .flex_shrink_0()
                                        .text_color(t.muted)
                                        .text_right()
                                        .child(marker),
                                })
                                .child(inline_spans(&item.spans, t, sky))
                        })
                        .collect::<Vec<_>>();
                    div()
                        .pl(px(6.))
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .children(rendered)
                        .into_any_element()
                }
                MdBlock::Table {
                    headers,
                    alignments,
                    rows,
                } => {
                    let header_cells = headers.iter().enumerate().map(|(column, spans)| {
                        table_cell(spans, alignments.get(column), true, t, sky)
                    });
                    let header = div()
                        .w_full()
                        .bg(t.pane_header)
                        .border_b_1()
                        .border_color(t.border_subtle)
                        .flex()
                        .children(header_cells);
                    let body_rows = rows.iter().enumerate().map(|(row_index, row)| {
                        let cells = row.iter().enumerate().map(|(column, spans)| {
                            table_cell(spans, alignments.get(column), false, t, sky)
                        });
                        div()
                            .w_full()
                            .border_t_1()
                            .border_color(t.border_subtle.opacity(0.55))
                            .when(row_index % 2 == 1, |element| {
                                element.bg(t.input_bg.opacity(0.38))
                            })
                            .flex()
                            .children(cells)
                    });
                    div()
                        .id(("md-table", block_index))
                        .w_full()
                        .overflow_x_scroll()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(t.border_subtle)
                        .flex()
                        .flex_col()
                        .child(header)
                        .children(body_rows)
                        .into_any_element()
                }
                MdBlock::Image { alt, url } => {
                    let path = base_dir.join(url);
                    if is_image_path(&path) && path.is_file() {
                        let preview_path = path.clone();
                        div()
                            .id(("md-image", block_index))
                            .max_w_full()
                            .cursor_pointer()
                            .child(
                                img(path)
                                    .max_w_full()
                                    .max_h(px(360.))
                                    .object_fit(ObjectFit::Contain)
                                    .rounded(px(8.)),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_related_file_preview(preview_path.clone(), None, Vec::new(), window, cx);
                            }))
                            .into_any_element()
                    } else {
                        div()
                            .text_size(px(11.))
                            .text_color(t.muted)
                            .child(format!(
                                "{}{alt}",
                                crate::i18n::tr("图片预览不可用：")
                            ))
                            .into_any_element()
                    }
                }
                MdBlock::Rule => div()
                    .h(px(1.))
                    .my(px(3.))
                    .bg(t.border_subtle)
                    .into_any_element(),
            })
            .collect()
    }
}

fn inline_spans(
    spans: &[MdInline],
    t: crate::ui::theme::Theme,
    link_tint: Hsla,
) -> StyledText {
    let mut text = String::new();
    let mut highlights = Vec::new();
    for span in spans {
        let (value, style) = match span {
            MdInline::Text(value) => (value.as_str(), None),
            MdInline::Bold(value) => (
                value.as_str(),
                Some(HighlightStyle {
                    font_weight: Some(FontWeight::BOLD),
                    ..Default::default()
                }),
            ),
            MdInline::Italic(value) => (
                value.as_str(),
                Some(HighlightStyle {
                    font_style: Some(FontStyle::Italic),
                    ..Default::default()
                }),
            ),
            MdInline::Strike(value) => (
                value.as_str(),
                Some(HighlightStyle {
                    color: Some(t.muted),
                    strikethrough: Some(StrikethroughStyle::default()),
                    ..Default::default()
                }),
            ),
            MdInline::Code(value) => {
                let start = text.len();
                text.push(' ');
                text.push_str(value);
                text.push(' ');
                highlights.push((
                    start..text.len(),
                    HighlightStyle {
                        color: Some(t.accent),
                        background_color: Some(t.input_bg),
                        ..Default::default()
                    },
                ));
                continue;
            }
            MdInline::Link { text, .. } => (
                text.as_str(),
                Some(HighlightStyle {
                    color: Some(link_tint),
                    underline: Some(UnderlineStyle {
                        thickness: px(1.),
                        color: Some(link_tint),
                        wavy: false,
                    }),
                    ..Default::default()
                }),
            ),
            MdInline::Image { alt, .. } => (alt.as_str(), None),
        };
        let start = text.len();
        text.push_str(value);
        if let Some(style) = style {
            highlights.push((start..text.len(), style));
        }
    }
    StyledText::new(text).with_highlights(highlights)
}

fn table_cell(
    spans: &[MdInline],
    alignment: Option<&MdAlign>,
    header: bool,
    t: crate::ui::theme::Theme,
    link_tint: Hsla,
    ) -> gpui::Div {
    div()
        .min_w(px(90.))
        .flex_1()
        .px(px(12.))
        .py(px(7.5))
        .when(header, |element| element.font_weight(FontWeight::SEMIBOLD))
        .when_some(alignment, |element, alignment| match alignment {
            MdAlign::Left => element.text_left(),
            MdAlign::Center => element.text_center(),
            MdAlign::Right => element.text_right(),
        })
        .text_size(px(11.5))
        .text_color(if header { t.text } else { t.text_secondary })
        .child(inline_spans(spans, t, link_tint))
}

fn segment(
    id: &'static str,
    label: &'static str,
    active: bool,
    t: crate::ui::theme::Theme,
    listener: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(20.))
        .px(px(8.))
        .rounded(px(5.))
        .cursor_pointer()
        .flex()
        .items_center()
        .text_size(px(10.5))
        .font_weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .bg(if active { t.surface } else { gpui::transparent_black() })
        .when(active, |element| element.border_1().border_color(t.border.opacity(0.8)))
        .text_color(if active { t.text } else { t.muted })
        .on_click(listener)
        .child(crate::i18n::tr(label))
}

fn path_insert_button(
    id: &'static str,
    path: &PathBuf,
    image_attachment: bool,
    t: crate::ui::theme::Theme,
    cx: &mut Context<AppView>,
) -> gpui::Stateful<gpui::Div> {
    let path = path.clone();
    button(id, "", ButtonStyle::Ghost, t)
        .h(px(26.))
        .px(px(7.))
        .gap(px(4.))
        .text_size(px(10.5))
        .child(crate::ui::icons::icon(crate::ui::icons::Icon::Terminal, 12., t.muted))
        .child(crate::i18n::tr("插入终端"))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.insert_path_into_active_terminal(&path, image_attachment, cx);
            this.close_modal(window, cx);
        }))
}

fn external_open_button(
    id: &'static str,
    path: &PathBuf,
    label: &'static str,
    t: crate::ui::theme::Theme,
    cx: &mut Context<AppView>,
) -> gpui::Stateful<gpui::Div> {
    let path = path.clone();
    button(id, "", ButtonStyle::Ghost, t)
        .h(px(26.))
        .px(px(7.))
        .gap(px(4.))
        .text_size(px(10.5))
        .child(crate::ui::icons::icon(crate::ui::icons::Icon::ExternalLink, 12., t.muted))
        .child(crate::i18n::tr(label))
        .on_click(cx.listener(move |this, _, _, cx| {
            let result = open_with_default_app(&path);
            this.message(result.map(|()| "已使用系统默认程序打开".into()), cx);
        }))
}

fn open_location_button(
    id: &'static str,
    path: &PathBuf,
    t: crate::ui::theme::Theme,
    cx: &mut Context<AppView>,
) -> gpui::Stateful<gpui::Div> {
    let folder = path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    button(id, "", ButtonStyle::Ghost, t)
        .h(px(26.))
        .px(px(7.))
        .gap(px(4.))
        .text_size(px(10.5))
        .child(crate::ui::icons::icon(crate::ui::icons::Icon::FolderSearch, 12., t.muted))
        .child(crate::i18n::tr("打开位置"))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.open_explorer(folder.clone(), cx);
        }))
}

fn open_with_default_app(path: &std::path::Path) -> Result<(), String> {
    crate::ui::open_external_target(&path.to_string_lossy())
}

fn info_card(title: &str, detail: &str, t: crate::ui::theme::Theme) -> AnyElement {
    div()
        .max_w(px(420.))
        .p(px(22.))
        .rounded(px(12.))
        .bg(t.input_bg)
        .border_1()
        .border_color(t.border_subtle)
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.))
        .text_center()
        .child(crate::ui::icons::icon(crate::ui::icons::Icon::File, 24., t.muted))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text)
                .child(crate::i18n::tr_cow(title).into_owned()),
        )
        .child(
            div()
                .text_size(px(11.5))
                .line_height(relative(1.5))
                .text_color(t.muted)
                .child(detail.to_owned()),
        )
        .into_any_element()
}

fn truncation_notice(t: crate::ui::theme::Theme) -> AnyElement {
    div()
        .mb(px(10.))
        .px(px(10.))
        .py(px(7.))
        .rounded(px(7.))
        .bg(t.warning.opacity(0.1))
        .border_1()
        .border_color(t.warning.opacity(0.25))
        .text_size(px(10.5))
        .text_color(t.warning)
        .child(crate::i18n::tr("文件超过 512 KiB，当前仅显示开头部分"))
        .into_any_element()
}
