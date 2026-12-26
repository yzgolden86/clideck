use super::{ButtonStyle, Modal, button, icon_button};
use crate::ui::{
    AppView, components::text_input::TextInput, icons::{Icon, icon}, theme::Theme,
};
use cm_core::snippets::PromptSnippet;
use gpui::{AnyElement, Context, FontWeight, Window, div, linear_color_stop, linear_gradient, prelude::*, px, rgba};

#[derive(Clone)]
pub(crate) struct SnippetEditDraft {
    pub id: Option<String>,
    pub title: gpui::Entity<TextInput>,
    pub category: gpui::Entity<TextInput>,
    pub content: gpui::Entity<TextInput>,
    pub pinned: bool,
}

pub(crate) struct SnippetsModalState {
    pub search: gpui::Entity<TextInput>,
    pub category: Option<String>,
    pub editing: Option<SnippetEditDraft>,
    pub confirm_delete: Option<String>,
}

impl AppView {
    pub(crate) fn open_snippets_action(
        &mut self,
        _: &crate::ui::OpenSnippets,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        self.close_modal(window, cx);
        let t = self.t();
        let search = cx.new(|cx| TextInput::new_borderless("", "搜索标题、分类或内容…", t, cx));
        window.focus(&search.read(cx).focus);
        self.form_subscriptions
            .push(cx.observe(&search, |_, _, cx| cx.notify()));
        self.modal = Some(Modal::Snippets(Box::new(SnippetsModalState {
            search,
            category: None,
            editing: None,
            confirm_delete: None,
        })));
        self.dropdown = None;
        cx.notify();
    }

    fn new_snippet_draft(
        &mut self,
        existing: Option<PromptSnippet>,
        cx: &mut Context<Self>,
    ) -> SnippetEditDraft {
        self.form_subscriptions.clear();
        let t = self.t();
        let (id, title_value, category_value, content_value, pinned) = existing.map_or_else(
            || (None, String::new(), "通用".to_owned(), String::new(), false),
            |snippet| {
                (
                    Some(snippet.id),
                    snippet.title,
                    snippet.category,
                    snippet.content,
                    snippet.pinned,
                )
            },
        );
        let title = cx.new(|cx| TextInput::new(&title_value, "例如：先分析再修改", t, cx));
        let category = cx.new(|cx| TextInput::new(&category_value, "分类", t, cx));
        let content = cx.new(|cx| {
            TextInput::new_multiline_with_height(
                &content_value,
                "输入多行 Prompt 或命令…",
                180.,
                t,
                cx,
            )
        });
        for input in [&title, &category, &content] {
            self.form_subscriptions
                .push(cx.observe(input, |_, _, cx| cx.notify()));
        }
        SnippetEditDraft {
            id,
            title,
            category,
            content,
            pinned,
        }
    }

    pub(crate) fn finish_snippet_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form_subscriptions.clear();
        if let Some(Modal::Snippets(state)) = &mut self.modal {
            state.editing = None;
            state.confirm_delete = None;
            let search = state.search.clone();
            self.form_subscriptions.push(cx.observe(&search, |_, _, cx| cx.notify()));
            window.focus(&search.read(cx).focus);
        }
        cx.notify();
    }

    pub(crate) fn save_snippet_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Snippets(state)) = self.modal.as_ref() else {
            return;
        };
        let Some(draft) = state.editing.as_ref() else {
            return;
        };
        let title = draft.title.read(cx).value().trim().to_owned();
        let category = draft.category.read(cx).value().trim().to_owned();
        let content = draft.content.read(cx).value().to_owned();
        if title.is_empty() {
            self.message(Err("请填写片段标题".into()), cx);
            return;
        }
        if content.trim().is_empty() {
            self.message(Err("请填写 Prompt 内容".into()), cx);
            return;
        }
        let mut snippet = PromptSnippet::new(
            title,
            if category.is_empty() { "通用".into() } else { category },
            content,
            draft.pinned,
        );
        if let Some(id) = &draft.id {
            snippet.id = id.clone();
        }
        let mut next = self.state.snippets.clone();
        next.upsert(snippet);
        match next.save(self.state.paths.snippets_path()) {
            Ok(()) => {
                self.state.snippets = next;
                self.finish_snippet_edit(window, cx);
                self.message(Ok("片段已保存".into()), cx);
            }
            Err(error) => self.message(Err(error.to_string()), cx),
        }
        cx.notify();
    }

    fn toggle_snippet_pin(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut next = self.state.snippets.clone();
        if next.toggle_pin(id) {
            match next.save(self.state.paths.snippets_path()) {
                Ok(()) => self.state.snippets = next,
                Err(error) => self.message(Err(error.to_string()), cx),
            }
        }
        cx.notify();
    }

    fn delete_snippet(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut next = self.state.snippets.clone();
        if next.delete(id) {
            match next.save(self.state.paths.snippets_path()) {
                Ok(()) => {
                    self.state.snippets = next;
                    if let Some(Modal::Snippets(state)) = &mut self.modal {
                        state.confirm_delete = None;
                        if state.category.as_deref().is_some_and(|category| {
                            category != "__pinned" && !self.state.snippets.categories().iter().any(|item| item == category)
                        }) {
                            state.category = None;
                        }
                    }
                }
                Err(error) => self.message(Err(error.to_string()), cx),
            }
        }
        cx.notify();
    }

    fn set_snippet_category(&mut self, category: Option<String>, cx: &mut Context<Self>) {
        if let Some(Modal::Snippets(state)) = &mut self.modal {
            state.category = category;
        }
        cx.notify();
    }

    fn paste_snippet_to_terminal(
        &mut self,
        content: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.paste_text_into_active_terminal(content, cx) {
            return;
        }
        self.close_modal(window, cx);
        self.message(Ok("已填入当前终端".into()), cx);
    }

    fn paste_snippet_to_visible_panes(
        &mut self,
        content: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = self.paste_text_into_visible_panes(content, cx);
        if count == 0 {
            self.message(Err("没有可用的终端".into()), cx);
            return;
        }
        self.close_modal(window, cx);
        self.message(Ok(format!("已同步填入 {count} 个分屏")), cx);
    }

    pub(super) fn render_snippets_shell(
        &self,
        state: &SnippetsModalState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.t();
        let viewport = window.viewport_size();
        let panel_w = (f32::from(viewport.width) - 64.).clamp(520., 680.);
        let panel_h = (f32::from(viewport.height) - 80.).clamp(400., 580.);
        let header_top = if t.is_dark { t.surface.opacity(0.92) } else { t.surface };
        let snippets = &self.state.snippets.snippets;

        let header = div()
            .h(px(46.))
            .flex_shrink_0()
            .px(px(14.))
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
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(icon(Icon::Bookmark, 15., t.accent))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(crate::i18n::tr("快捷 Prompt 片段库")),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded_full()
                            .bg(t.input_bg)
                            .border_1()
                            .border_color(t.border_subtle)
                            .text_size(px(10.))
                            .font_family("Cascadia Mono")
                            .text_color(t.muted)
                            .child(snippets.len().to_string()),
                    ),
            )
            .when(state.editing.is_none(), |bar| {
                bar.child(
                    button("snippet-create", "", ButtonStyle::Primary, t)
                        .h(px(26.))
                        .px(px(9.))
                        .gap(px(4.))
                        .text_size(px(10.5))
                        .child(icon(Icon::Plus, 12., t.accent_fg))
                        .child(crate::i18n::tr("新建片段"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let draft = this.new_snippet_draft(None, cx);
                            if let Some(Modal::Snippets(state)) = &mut this.modal {
                                state.editing = Some(draft.clone());
                            }
                            window.focus(&draft.title.read(cx).focus);
                            cx.notify();
                        })),
                )
            })
            .child(
                icon_button("close-snippets", Icon::X, "关闭片段库", t)
                    .w(px(23.))
                    .h(px(23.))
                    .rounded(px(6.))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_modal(window, cx);
                    })),
            );

        let body: AnyElement = if let Some(draft) = &state.editing {
            self.render_snippet_editor(draft, t, cx).into_any_element()
        } else {
            self.render_snippet_list(state, t, cx).into_any_element()
        };

        div()
            .id("snippets-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(if t.is_dark { 0x00000099 } else { 0x0000004d }))
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_modal(window, cx);
            }))
            .child(
                div()
                    .id("snippets-panel")
                    .w(px(panel_w))
                    .h(px(panel_h))
                    .rounded(px(13.))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.border_strong)
                    .shadow_lg()
                    .overflow_hidden()
                    .occlude()
                    .flex()
                    .flex_col()
                    .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
                    .child(header)
                    .child(body),
            )
            .into_any_element()
    }

    fn render_snippet_list(
        &self,
        state: &SnippetsModalState,
        t: crate::ui::theme::Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let query = state.search.read(cx).value().trim().to_lowercase();
        let categories = self.state.snippets.categories();
        let visible_panes = self.visible_terminal_tabs().len();
        let mut filters = vec![
            ("__all".to_owned(), "全部".to_owned(), None),
            ("__pinned".to_owned(), "置顶".to_owned(), Some("__pinned".to_owned())),
        ];
        filters.extend(categories.iter().cloned().map(|name| (name.clone(), name.clone(), Some(name))));
        let filter_row = div()
            .flex()
            .flex_wrap()
            .gap(px(5.))
            .children(filters.into_iter().enumerate().map(|(filter_idx, (key, label, category))| {
                let active = state.category == category;
                let next_category = if key == "__all" { None } else if key == "__pinned" { Some("__pinned".into()) } else { Some(key) };
                div()
                    .id(gpui::SharedString::from(format!("snippet-category-{filter_idx}-{label}")))
                    .h(px(22.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .text_size(px(10.))
                    .text_color(if active { t.text } else { t.muted })
                    .bg(if active { t.surface_hover } else { gpui::transparent_black() })
                    .when(active, |style| style.border_1().border_color(t.border))
                    .hover(|style| style.bg(t.surface_hover))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_snippet_category(next_category.clone(), cx)))
                    .child(crate::i18n::tr_cow(&label).into_owned())
            }));
        let filtered = self
            .state
            .snippets
            .snippets
            .iter()
            .filter(|snippet| match state.category.as_deref() {
                Some("__pinned") => snippet.pinned,
                Some(category) => snippet.category == category,
                None => true,
            })
            .filter(|snippet| {
                query.is_empty()
                    || format!("{} {} {}", snippet.title, snippet.category, snippet.content)
                        .to_lowercase()
                        .contains(&query)
            })
            .cloned()
            .collect::<Vec<_>>();
        let is_empty = filtered.is_empty();
        let cards = filtered.into_iter().enumerate().map(|(index, snippet)| {
            let snippet_id = snippet.id.clone();
            let delete_id = snippet.id.clone();
            let content = snippet.content.clone();
            let edit_snippet = snippet.clone();
            let preview = snippet.content.replace('\n', " ↵ ");
            let preview = preview.chars().take(140).collect::<String>();
            div()
                .id(("snippet-card", index))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(10.))
                .bg(t.input_bg.opacity(0.68))
                .border_1()
                .border_color(t.border_subtle)
                .hover(|style| style.bg(t.surface_hover).border_color(t.border_strong))
                .flex()
                .flex_col()
                .gap(px(7.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(icon(
                                    if snippet.pinned { Icon::Pin } else { Icon::Bookmark },
                                    12.,
                                    if snippet.pinned { t.accent } else { t.muted },
                                ))
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.text)
                                        .child(snippet.title),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .px(px(6.))
                                        .py(px(1.5))
                                        .rounded(px(5.))
                                        .bg(t.accent.opacity(0.12))
                                        .text_size(px(9.5))
                                        .text_color(t.accent)
                                        .child(crate::i18n::tr_cow(&snippet.category).into_owned()),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(3.))
                                .child(
                                    button(format!("snippet-paste-{index}"), "填入", ButtonStyle::Secondary, t)
                                        .h(px(24.))
                                        .px(px(9.))
                                        .text_size(px(10.5))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.paste_snippet_to_terminal(&content, window, cx)
                                        })),
                                )
                                .when(visible_panes > 1, |row| {
                                    let content = snippet.content.clone();
                                    row.child(
                                        button(format!("snippet-broadcast-{index}"), "", ButtonStyle::Ghost, t)
                                            .h(px(24.))
                                            .px(px(7.))
                                            .gap(px(4.))
                                            .text_size(px(10.))
                                            .child(icon(Icon::SplitHorizontal, 11.5, t.muted))
                                            .child(crate::i18n::tr("群发分屏"))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.paste_snippet_to_visible_panes(&content, window, cx)
                                            })),
                                    )
                                })
                                .child(
                                    icon_button(
                                        format!("snippet-pin-{index}"),
                                        Icon::Pin,
                                        if snippet.pinned { "取消置顶" } else { "置顶" },
                                        t,
                                    )
                                    .w(px(22.))
                                    .h(px(22.))
                                    .rounded(px(5.))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_snippet_pin(&snippet_id, cx)
                                    })),
                                )
                                .child(
                                    icon_button(format!("snippet-edit-{index}"), Icon::Edit, "编辑片段", t)
                                        .w(px(22.))
                                        .h(px(22.))
                                        .rounded(px(5.))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            let draft = this.new_snippet_draft(Some(edit_snippet.clone()), cx);
                                            if let Some(Modal::Snippets(state)) = &mut this.modal {
                                                state.editing = Some(draft.clone());
                                            }
                                            window.focus(&draft.title.read(cx).focus);
                                            cx.notify();
                                        })),
                                )
                                .child({
                                    let awaiting_confirm =
                                        state.confirm_delete.as_deref() == Some(delete_id.as_str());
                                    if awaiting_confirm {
                                        button(
                                            format!("snippet-delete-confirm-{index}"),
                                            "确认删除",
                                            ButtonStyle::Danger,
                                            t,
                                        )
                                        .h(px(22.))
                                        .px(px(7.))
                                        .text_size(px(10.))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.delete_snippet(&delete_id, cx)
                                        }))
                                        .into_any_element()
                                    } else {
                                        icon_button(
                                            format!("snippet-delete-{index}"),
                                            Icon::Trash,
                                            "删除片段",
                                            t,
                                        )
                                        .w(px(22.))
                                        .h(px(22.))
                                        .rounded(px(5.))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(Modal::Snippets(state)) = &mut this.modal {
                                                state.confirm_delete = Some(delete_id.clone());
                                            }
                                            cx.notify();
                                        }))
                                        .into_any_element()
                                    }
                                }),
                        ),
                )
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_size(px(11.5))
                        .text_color(t.text_secondary)
                        .child(preview),
                )
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(14.))
                    .py(px(9.))
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .h(px(30.))
                            .px(px(9.))
                            .rounded(px(8.))
                            .bg(t.input_bg)
                            .border_1()
                            .border_color(t.border_subtle)
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(icon(Icon::Search, 13., t.muted))
                            .child(div().flex_1().min_w_0().child(state.search.clone())),
                    )
                    .child(filter_row),
            )
            .child(
                div()
                    .id("snippets-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(14.))
                    .py(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .when(is_empty, |list| {
                        list.child(
                            div()
                                .py(px(36.))
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(8.))
                                .child(icon(Icon::Bookmark, 22., t.muted.opacity(0.6)))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(t.muted)
                                        .child(crate::i18n::tr("未找到匹配的 Prompt 片段")),
                                ),
                        )
                    })
                    .children(cards),
            )
    }

    fn render_snippet_editor(
        &self,
        draft: &SnippetEditDraft,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let title = if draft.id.is_some() { "编辑 Prompt 片段" } else { "新建 Prompt 片段" };
        let fields = div()
            .flex()
            .gap(px(12.))
            .child(snippet_field("标题", draft.title.clone(), t))
            .child(snippet_field("分类", draft.category.clone(), t));
        let quick_categories = ["规划", "代码", "润色", "排障", "通用"]
            .into_iter()
            .map(|category| {
                let category_input = draft.category.clone();
                button(format!("snippet-quick-category-{category}"), category, ButtonStyle::Ghost, t)
                    .h(px(22.))
                    .px(px(7.))
                    .text_size(px(9.5))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        category_input.update(cx, |input, cx| input.set(category, cx));
                    }))
            });
        let pin_toggle = div()
            .id("snippet-pinned-toggle")
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(7.))
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(Modal::Snippets(state)) = &mut this.modal {
                    if let Some(draft) = &mut state.editing {
                        draft.pinned = !draft.pinned;
                    }
                }
                cx.notify();
            }))
            .child(crate::ui::components::switch_knob(draft.pinned, t))
            .child(div().text_size(px(11.)).text_color(t.text_secondary).child(crate::i18n::tr("置顶显示")));
        let footer = div()
            .h(px(48.))
            .flex_shrink_0()
            .px(px(18.))
            .border_t_1()
            .border_color(t.border_subtle)
            .flex()
            .items_center()
            .justify_between()
            .child(pin_toggle)
            .child(
                div()
                    .flex()
                    .gap(px(7.))
                    .child(
                        button("snippet-cancel", "取消", ButtonStyle::Secondary, t)
                            .h(px(28.))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.finish_snippet_edit(window, cx);
                            })),
                    )
                    .child(
                        button("snippet-save", "保存片段", ButtonStyle::Primary, t)
                            .h(px(28.))
                            .px(px(12.))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_snippet_draft(window, cx);
                            })),
                    ),
            );
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("snippet-editor-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(18.))
                    .py(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div().flex().items_center().gap(px(8.))
                            .child(
                                button("snippet-editor-back", "← 返回列表", ButtonStyle::Ghost, t)
                                    .h(px(26.)).px(px(7.)).text_size(px(10.5))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.finish_snippet_edit(window, cx);
                                    })),
                            )
                            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(crate::i18n::tr(title))),
                    )
                    .child(fields)
                    .child(div().flex().gap(px(5.)).children(quick_categories))
                    .child(div().text_size(px(10.5)).text_color(t.muted).child(crate::i18n::tr("Prompt 内容")))
                    .child(div().flex_shrink_0().child(draft.content.clone())),
            )
            .child(footer)
    }
}

fn snippet_field(label: &'static str, input: gpui::Entity<TextInput>, t: Theme) -> gpui::Div {
    div()
        .flex_1().min_w_0().flex().flex_col().gap(px(5.))
        .child(div().text_size(px(10.5)).text_color(t.muted).child(crate::i18n::tr(label)))
        .child(input)
}
