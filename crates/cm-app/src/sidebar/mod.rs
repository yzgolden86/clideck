use crate::{
    modals::Modal,
    state::ItemId,
    ui::{
        AppView, ContextMenu, OpenPalette,
        components::{ButtonStyle, button, icon_button},
        icons::{Icon, cli_brand_logo, default_folder_color, icon},
        theme::{Theme, color},
    },
};
use cm_core::{
    model::{ProjectFilter, TreeNode},
    presets::find_preset,
};
use gpui::{
    AnyElement, Context, CursorStyle, FontWeight, IntoElement, MouseButton, Render, Window,
    anchored, deferred, div, linear_color_stop, linear_gradient, prelude::*, px,
};

#[derive(Clone)]
struct TreeDrag {
    item: ItemId,
    label: String,
    theme: Theme,
}
impl Render for TreeDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(12.))
            .py(px(7.))
            .bg(self.theme.surface)
            .text_color(self.theme.text)
            .rounded(px(8.))
            .border_1()
            .border_color(self.theme.accent)
            .shadow_md()
            .child(self.label.clone())
    }
}

struct Tooltip(String, Theme);
impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(480.))
            .p(px(9.))
            .rounded(px(7.))
            .bg(self.1.surface)
            .border_1()
            .border_color(self.1.border_strong)
            .text_color(self.1.text)
            .text_size(px(11.))
            .child(crate::i18n::tr_cow(&self.0).into_owned())
    }
}

fn indent_guides(depth: usize, t: Theme) -> gpui::Div {
    div()
        .absolute()
        .inset_0()
        .children((0..depth).map(|level| {
            div()
                .absolute()
                .left(px(12. + level as f32 * 14.))
                .top_0()
                .bottom_0()
                .w(px(1.))
                .bg(t.border_subtle)
        }))
}

pub(crate) const HERDR_PANEL_DEFAULT_H: f32 = 152.0;

pub(crate) fn herdr_panel_bounds(viewport_h: f32) -> (f32, f32) {
    let min_h = 84.0_f32;
    let max_h = (viewport_h - 340.0)
        .min(viewport_h * 0.46)
        .min(380.0)
        .max(min_h);
    (min_h, max_h)
}

impl AppView {
    pub fn render_sidebar(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.t();
        if self.sidebar_hidden {
            return div().into_any_element();
        }
        let viewport_h = f32::from(window.viewport_size().height);
        let tree = self.state.tree(self.search.read(cx).value());
        let empty = tree.is_empty();
        let mut rows = Vec::new();
        self.tree_rows(tree, 0, cx, &mut rows);
        let counts = [
            self.state.projects.len(),
            self.state.open_ids.len(),
            self.state.projects.iter().filter(|p| p.pinned).count(),
        ];
        let width = self.active_sidebar_width();
        div()
            .flex()
            .h_full()
            .w(px(width + 4.))
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(width))
                    .h_full()
                    .bg(t.sidebar)
                    .border_r_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .px(px(12.))
                            .pt(px(6.))
                            .pb(px(10.))
                            .flex()
                            .flex_col()
                            .gap(px(9.))
                            // Top row matching upstream CLI-Manager: Projects + compact icons + pill "+ 新建"
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.accent)
                                            .child(crate::i18n::tr("项目")),
                                    )
                                    .child(div().flex_1())
                                    .child(
                                        icon_button(
                                            "new-group",
                                            Icon::FolderPlus,
                                            "新建分组 (Ctrl+Shift+N)",
                                            t,
                                        )
                                        .rounded(px(7.))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_group(None, None, window, cx)
                                        })),
                                    )
                                    .child(
                                        div()
                                            .id("new-project")
                                            .w(px(26.))
                                            .h(px(26.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(7.))
                                            .flex_shrink_0()
                                            .cursor_pointer()
                                            .tab_stop(true)
                                            .bg(t.accent.opacity(0.14))
                                            .border_1()
                                            .border_color(t.accent.opacity(0.32))
                                            .hover(move |s| {
                                                s.bg(t.accent.opacity(0.24))
                                                    .border_color(t.accent.opacity(0.5))
                                            })
                                            .active(move |s| s.bg(t.selected))
                                            .child(icon(Icon::Plus, 14., t.accent))
                                            .tooltip(move |_, cx| {
                                                cx.new(|_| Tooltip("新建项目 (Ctrl+N)".into(), t))
                                                    .into()
                                            })
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_project(None, None, false, window, cx)
                                            })),
                                    ),
                            )
                            // Whisper-quiet search input
                            .child(
                                div()
                                    .h(px(30.))
                                    .flex()
                                    .items_center()
                                    .gap(px(7.))
                                    .px(px(10.))
                                    .rounded(px(10.))
                                    .bg(t.input_bg)
                                    .border_1()
                                    .border_color(t.border.opacity(0.65))
                                    .child(icon(Icon::Search, 12.5, t.muted))
                                    .child(div().flex_1().min_w_0().child(self.search.clone()))
                                    .when(!self.search.read(cx).value().is_empty(), |s| {
                                        s.child(
                                            icon_button("clear-search", Icon::X, "清空搜索", t)
                                                .w(px(18.))
                                                .h(px(18.))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.search
                                                        .update(cx, |input, cx| input.set("", cx))
                                                })),
                                        )
                                    }),
                            )
                            // Clean recessed segmented filter track
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .p(px(2.))
                                    .gap(px(2.))
                                    .rounded(px(8.))
                                    .bg(t.input_bg)
                                    .border_1()
                                    .border_color(t.border_subtle)
                                    .children(
                                        [
                                            (ProjectFilter::All, "全部"),
                                            (ProjectFilter::Open, "运行中"),
                                            (ProjectFilter::Pinned, "置顶"),
                                        ]
                                        .into_iter()
                                        .enumerate()
                                        .map(|(index, (filter, label))| {
                                            let active = self.state.filter == filter;
                                            button(
                                                format!("filter-{index}"),
                                                "",
                                                ButtonStyle::Ghost,
                                                t,
                                            )
                                            .flex_1()
                                            .h(px(23.))
                                            .px(px(5.))
                                            .gap(px(4.))
                                            .text_size(px(11.))
                                            .rounded(px(6.))
                                            .when(active, |s| {
                                                s.bg(t.surface)
                                                    .border_color(t.border.opacity(0.75))
                                                    .text_color(t.text)
                                            })
                                            .child(crate::i18n::tr(label))
                                            .child(
                                                div()
                                                    .text_size(px(9.5))
                                                    .text_color(if active {
                                                        t.accent
                                                    } else {
                                                        t.muted
                                                    })
                                                    .child(counts[index].to_string()),
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.state.filter = filter;
                                                cx.notify();
                                            }))
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("project-tree")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px(px(8.))
                            .children(rows)
                            .when(empty, |s| {
                                s.child(
                                    div()
                                        .p(px(18.))
                                        .text_size(px(11.5))
                                        .text_color(t.muted)
                                        .child(crate::i18n::tr(if self.state.projects.is_empty() {
                                            "点击上方“+”添加第一个项目。"
                                        } else {
                                            "没有匹配的项目"
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .id("root-drop")
                                    .h(px(24.))
                                    .mt(px(4.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(7.))
                                    .text_size(px(10.))
                                    .text_color(gpui::transparent_black())
                                    .drag_over::<TreeDrag>(move |s, _, _, _| {
                                        s.bg(t.selected)
                                            .border_1()
                                            .border_color(t.accent)
                                            .text_color(t.accent)
                                    })
                                    .on_drop(cx.listener(|this, drag: &TreeDrag, _, cx| {
                                        let result = this.state.move_item(&drag.item, None, None);
                                        this.changed(result, cx);
                                    }))
                                    .child(crate::i18n::tr("拖放到根级")),
                            ),
                    )
                    // Collapsible & vertically resizable live Herdr Core sessions section
                    .when(!self.workspace.herdr_terminals.is_empty(), |s| {
                        let teal: gpui::Hsla = gpui::rgb(0x14b8a6).into();
                        let collapsed = self.workspace.herdr_section_collapsed;
                        let count = self.workspace.herdr_terminals.len();
                        let (min_h, max_h) = herdr_panel_bounds(viewport_h);
                        let natural_h = (count as f32) * 29.0 + 2.0;
                        let list_h = self
                            .herdr_panel_height
                            .clamp(min_h, max_h)
                            .min(natural_h.max(29.0));
                        let resizing_now = self.herdr_resizing;
                        let items: Vec<_> = self
                            .workspace
                            .herdr_terminals
                            .iter()
                            .map(|term| {
                                let attached = self.is_herdr_address_attached(&term.address, cx);
                                (term.clone(), attached)
                            })
                            .collect();
                        s.child(
                            div()
                                .flex_shrink_0()
                                .when(collapsed, |s| s.border_t_1().border_color(t.border_subtle))
                                .flex()
                                .flex_col()
                                .when(!collapsed, |s| {
                                    s.child(
                                        div()
                                            .id("herdr-panel-resizer")
                                            .group("herdr-resizer")
                                            .h(px(8.))
                                            .w_full()
                                            .cursor(CursorStyle::ResizeUpDown)
                                            .border_t_1()
                                            .border_color(if resizing_now {
                                                t.accent.opacity(0.6)
                                            } else {
                                                t.border_subtle
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .tooltip(move |_, cx| {
                                                cx.new(|_| {
                                                    Tooltip(
                                                        "上下拖动调整高度 · 双击恢复默认".into(),
                                                        t,
                                                    )
                                                })
                                                .into()
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(
                                                    move |this,
                                                          event: &gpui::MouseDownEvent,
                                                          _,
                                                          cx| {
                                                        if event.click_count >= 2 {
                                                            this.herdr_resizing = false;
                                                            this.herdr_panel_height =
                                                                HERDR_PANEL_DEFAULT_H;
                                                        } else {
                                                            this.herdr_resizing = true;
                                                            this.herdr_resize_start_y =
                                                                f32::from(event.position.y);
                                                            this.herdr_resize_start_h = list_h;
                                                        }
                                                        cx.notify();
                                                    },
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .w(px(if resizing_now { 40. } else { 28. }))
                                                    .h(px(2.5))
                                                    .rounded_full()
                                                    .bg(if resizing_now {
                                                        t.accent
                                                    } else {
                                                        t.border_strong.opacity(0.65)
                                                    })
                                                    .group_hover("herdr-resizer", move |s| {
                                                        s.w(px(40.)).bg(t.accent.opacity(0.85))
                                                    }),
                                            ),
                                    )
                                })
                                .child(
                                    div()
                                        .px(px(8.))
                                        .pt(px(if collapsed { 6. } else { 1. }))
                                        .pb(px(6.))
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.))
                                        .child(
                                            div()
                                                .id("herdr-section-header")
                                                .h(px(24.))
                                                .px(px(4.))
                                                .rounded(px(6.))
                                                .flex()
                                                .items_center()
                                                .gap(px(5.))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.surface_hover.opacity(0.65)))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.workspace.herdr_section_collapsed =
                                                        !this.workspace.herdr_section_collapsed;
                                                    cx.notify();
                                                }))
                                                .child(icon(
                                                    if collapsed {
                                                        Icon::ChevronRight
                                                    } else {
                                                        Icon::ChevronDown
                                                    },
                                                    11.,
                                                    t.muted,
                                                ))
                                                .child(
                                                    div()
                                                        .w(px(10.))
                                                        .h(px(10.))
                                                        .rounded_full()
                                                        .bg(teal.opacity(0.22))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .child(
                                                            div()
                                                                .w(px(5.5))
                                                                .h(px(5.5))
                                                                .rounded_full()
                                                                .bg(teal),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .whitespace_nowrap()
                                                        .text_size(px(11.))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(t.text_secondary)
                                                        .child(crate::i18n::tr("Herdr 活跃会话")),
                                                )
                                                .child(
                                                    div()
                                                        .h(px(17.))
                                                        .px(px(6.))
                                                        .rounded_full()
                                                        .bg(t.surface)
                                                        .border_1()
                                                        .border_color(teal.opacity(0.32))
                                                        .flex()
                                                        .items_center()
                                                        .text_size(px(9.5))
                                                        .text_color(teal)
                                                        .child(count.to_string()),
                                                )
                                                .child(
                                                    icon_button(
                                                        "herdr-sidebar-refresh",
                                                        Icon::RotateCw,
                                                        "刷新 Herdr 会话列表",
                                                        t,
                                                    )
                                                    .w(px(20.))
                                                    .h(px(20.))
                                                    .rounded(px(5.))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.refresh_herdr(cx);
                                                    })),
                                                ),
                                        )
                                        .when(!collapsed, |s| {
                                            s.child(
                                                div()
                                                    .id("herdr-sessions-list")
                                                    .h(px(list_h))
                                                    .overflow_y_scroll()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.))
                                            .children(items.into_iter().map(|(term, attached)| {
                                                let short_agent =
                                                    crate::workspace::herdr_bridge::short_agent_label(
                                                        &term.agent,
                                                    );
                                                let folder = term
                                                    .cwd
                                                    .as_deref()
                                                    .and_then(|p| std::path::Path::new(p).file_name())
                                                    .and_then(|n| n.to_str())
                                                    .unwrap_or("")
                                                    .to_string();
                                                let label = if !folder.is_empty() {
                                                    format!("{short_agent} · {folder}")
                                                } else if let Some(w) = &term.where_label {
                                                    format!("{short_agent} · {w}")
                                                } else {
                                                    short_agent.clone()
                                                };
                                                let st =
                                                    crate::workspace::herdr_bridge::map_herdr_status(
                                                        &term.state,
                                                        term.status.as_deref(),
                                                    );
                                                let dot_color: gpui::Hsla = match st {
                                                    crate::workspace::agent_monitor::AgentStatus::Idle => {
                                                        t.green
                                                    }
                                                    other => gpui::rgb(other.color_hex()).into(),
                                                };
                                                let tip_text = format!(
                                                    "{} ({})\n目录：{}\n状态：{} · 左键接入 · 右键管理/终止",
                                                    short_agent,
                                                    term.address,
                                                    term.cwd.as_deref().unwrap_or("未知"),
                                                    st.label()
                                                );
                                                let addr = term.address.clone();
                                                let row_term = term.clone();
                                                let menu_term = term.clone();
                                                div()
                                                    .id(gpui::SharedString::from(format!(
                                                        "herdr-term-{addr}"
                                                    )))
                                                    .h(px(27.))
                                                    .px(px(7.))
                                                    .rounded(px(7.))
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.))
                                                    .cursor_pointer()
                                                    .when(attached, |s| s.bg(teal.opacity(0.11)))
                                                    .hover(|s| s.bg(t.surface_hover.opacity(0.8)))
                                                    .when(self.modal.is_none() && self.menu.is_none() && self.workspace.herdr_menu.is_none(), |s| {
                                                        s.tooltip(move |_, cx| {
                                                            cx.new(|_| Tooltip(tip_text.clone(), t))
                                                                .into()
                                                        })
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.workspace.herdr_menu = None;
                                                            this.attach_herdr_terminal(
                                                                row_term.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                    .on_mouse_down(
                                                        MouseButton::Right,
                                                        cx.listener(
                                                            move |this, event: &gpui::MouseDownEvent, window, cx| {
                                                                window.focus(&this.focus);
                                                                this.menu = None;
                                                                this.workspace.herdr_menu = Some(
                                                                    crate::workspace::HerdrMenu {
                                                                        term: menu_term.clone(),
                                                                        position: event.position,
                                                                    },
                                                                );
                                                                cx.stop_propagation();
                                                                cx.notify();
                                                            },
                                                        ),
                                                    )
                                                    .child(
                                                        div()
                                                            .w(px(6.))
                                                            .h(px(6.))
                                                            .flex_shrink_0()
                                                            .rounded_full()
                                                            .bg(dot_color),
                                                    )
                                                    .child(cli_brand_logo(&short_agent, 15.5, t))
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .whitespace_nowrap()
                                                            .text_size(px(11.5))
                                                            .text_color(if attached {
                                                                t.text
                                                            } else {
                                                                t.text_secondary
                                                            })
                                                            .child(label),
                                                    )
                                                    .child(
                                                        div()
                                                            .h(px(16.))
                                                            .px(px(5.))
                                                            .flex_shrink_0()
                                                            .rounded_full()
                                                            .bg(if attached {
                                                                teal.opacity(0.2)
                                                            } else {
                                                                t.input_bg
                                                            })
                                                            .border_1()
                                                            .border_color(if attached {
                                                                teal.opacity(0.45)
                                                            } else {
                                                                t.border_subtle
                                                            })
                                                            .flex()
                                                            .items_center()
                                                            .font_family("Cascadia Mono")
                                                            .text_size(px(9.))
                                                            .text_color(if attached {
                                                                teal
                                                            } else {
                                                                t.muted
                                                            })
                                                            .child(addr),
                                                    )
                                            })),
                                    )
                                }),
                            ),
                        )
                    })
                    // Ultra-clean icon-only bottom utility dock (Command Palette, Theme toggle, Settings)
                    .child(
                        div()
                            .h(px(40.))
                            .px(px(10.))
                            .flex_shrink_0()
                            .border_t_1()
                            .border_color(t.border_subtle)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(
                                        icon_button(
                                            "palette-button",
                                            Icon::Command,
                                            "快捷面板 (Ctrl+P)",
                                            t,
                                        )
                                        .w(px(30.))
                                        .h(px(28.))
                                        .rounded(px(7.))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_palette(&OpenPalette, window, cx)
                                        })),
                                    )
                                    .child(
                                        icon_button(
                                            "quick-theme-button",
                                            if t.is_dark { Icon::Sun } else { Icon::Moon },
                                            if t.is_dark {
                                                "切换到浅色模式"
                                            } else {
                                                "切换到深色模式"
                                            },
                                            t,
                                        )
                                        .w(px(30.))
                                        .h(px(28.))
                                        .rounded(px(7.))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_dark_light(cx)
                                        })),
                                    )
                                    .child(
                                        icon_button(
                                            "snippets-button",
                                            Icon::Bookmark,
                                            "常用指令与 Prompt 片段库 (Ctrl+Shift+P)",
                                            t,
                                        )
                                        .w(px(30.))
                                        .h(px(28.))
                                        .rounded(px(7.))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_snippets(window, cx)
                                        })),
                                    )
                            )
                            .child(
                                icon_button("settings-button", Icon::Settings, "设置 (Ctrl+,)", t)
                                    .w(px(30.))
                                    .h(px(28.))
                                    .rounded(px(7.))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_settings(window, cx)
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .id("sidebar-resize")
                    .w(px(4.))
                    .h_full()
                    .cursor(CursorStyle::ResizeLeftRight)
                    .hover(|s| s.bg(t.accent.opacity(0.35)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                            this.resizing = true;
                            this.resize_start =
                                f32::from(event.position.x) - this.state.settings.sidebar_width;
                            cx.stop_propagation();
                        }),
                    ),
            )
            .into_any_element()
    }

    fn tree_rows(
        &self,
        nodes: Vec<TreeNode>,
        depth: usize,
        cx: &mut Context<Self>,
        rows: &mut Vec<AnyElement>,
    ) {
        let t = self.t();
        let searching = !self.search.read(cx).value().trim().is_empty()
            || self.state.filter != ProjectFilter::All;
        for node in nodes {
            match node {
                TreeNode::Group {
                    group,
                    children,
                    project_count,
                } => {
                    let item = ItemId::Group(group.id.clone());
                    let select_id = group.id.clone();
                    let menu_item = item.clone();
                    let drop_id = group.id.clone();
                    let reorder_target = item.clone();
                    let reorder_parent = group.parent_id.clone();
                    let expanded = !group.collapsed || searching;
                    rows.push(
                        div()
                            .id(gpui::SharedString::from(format!(
                                "before-group-{}",
                                group.id
                            )))
                            .h(px(3.))
                            .w_full()
                            .drag_over::<TreeDrag>(move |s, _, _, _| s.bg(t.accent))
                            .on_drop(cx.listener(move |this, drag: &TreeDrag, _, cx| {
                                let result = this.state.move_item(
                                    &drag.item,
                                    reorder_parent.as_deref(),
                                    Some(&reorder_target),
                                );
                                this.changed(result, cx);
                            }))
                            .into_any_element(),
                    );
                    rows.push(
                        div()
                            .id(gpui::SharedString::from(format!("group-{}", group.id)))
                            .relative()
                            .flex()
                            .items_center()
                            .h(px(31.))
                            .gap(px(6.))
                            .pl(px(6. + depth as f32 * 14.))
                            .pr(px(8.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_hover))
                            .drag_over::<TreeDrag>(move |s, _, _, _| {
                                s.bg(t.selected).border_1().border_color(t.accent)
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                window.focus(&this.focus);
                                let result = this.state.collapse(&select_id);
                                this.changed(result, cx);
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(
                                    move |this, event: &gpui::MouseDownEvent, window, cx| {
                                        window.focus(&this.focus);
                                        this.menu = Some(ContextMenu {
                                            item: menu_item.clone(),
                                            position: event.position,
                                        });
                                        cx.stop_propagation();
                                        cx.notify();
                                    },
                                ),
                            )
                            .on_drag(
                                TreeDrag {
                                    item,
                                    label: group.name.clone(),
                                    theme: t,
                                },
                                |drag, _, _, cx| cx.new(|_| drag.clone()),
                            )
                            .on_drop(cx.listener(move |this, drag: &TreeDrag, _, cx| {
                                let result =
                                    this.state.move_item(&drag.item, Some(&drop_id), None);
                                this.changed(result, cx);
                            }))
                            .child(indent_guides(depth, t))
                            .child(icon(
                                if expanded {
                                    Icon::ChevronDown
                                } else {
                                    Icon::ChevronRight
                                },
                                11.,
                                t.muted,
                            ))
                            .child(icon(
                                if expanded {
                                    Icon::FolderOpen
                                } else {
                                    Icon::Folder
                                },
                                15.,
                                color(&group.color, default_folder_color(t.is_dark)),
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text)
                                    .child(group.name),
                            )
                            .when(!group.bound_path.is_empty(), |s| {
                                s.child(icon(Icon::Link, 11., t.muted))
                            })
                            .child(
                                div()
                                    .px(px(5.))
                                    .py(px(0.5))
                                    .rounded_full()
                                    .bg(t.input_bg)
                                    .font_family("Cascadia Mono")
                                    .text_color(t.muted)
                                    .text_size(px(9.5))
                                    .child(project_count.to_string()),
                            )
                            .into_any_element(),
                    );
                    if expanded {
                        self.tree_rows(children, depth + 1, cx, rows);
                    }
                }
                TreeNode::Project { project } => {
                    let item = ItemId::Project(project.id.clone());
                    let id = project.id.clone();
                    let menu_item = item.clone();
                    let target = item.clone();
                    let parent = project.group_id.clone();
                    let preset = find_preset(&project.cli_tool);
                    let accent = color(
                        &project.color,
                        preset
                            .map(|p| color(p.accent_hex, t.accent))
                            .unwrap_or(t.accent),
                    );
                    let selected = self.state.selected.as_deref() == Some(&project.id);
                    let info = self.state.health.get(&project.id);
                    let invalid = info.is_some_and(|i| !i.healthy);
                    let branch = info.and_then(|i| i.branch.clone());
                    let path = self.state.path(&project);
                    let tip = if invalid {
                        format!("目录不存在或不是文件夹：{path}")
                    } else {
                        path
                    };
                    let ext_id = project.id.clone();
                    let row_group: gpui::SharedString = format!("proj-row-{}", project.id).into();
                    rows.push(
                        div()
                            .id(gpui::SharedString::from(format!("project-{}", project.id)))
                            .group(row_group.clone())
                            .relative()
                            .flex()
                            .items_center()
                            .h(px(33.))
                            .my(px(1.))
                            .gap(px(8.))
                            .pl(px(18. + depth as f32 * 14.))
                            .pr(px(6.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_hover.opacity(0.72)))
                            .when(selected, |s| {
                                s.bg(linear_gradient(
                                    90.,
                                    linear_color_stop(
                                        accent.opacity(if t.is_dark { 0.16 } else { 0.12 }),
                                        0.,
                                    ),
                                    linear_color_stop(accent.opacity(0.02), 1.),
                                ))
                                .border_1()
                                .border_color(accent.opacity(0.20))
                            })
                            .when(selected, |s| {
                                // Refined soft-glow selection bar inspired by modern desktop IDEs.
                                s.child(
                                    div()
                                        .absolute()
                                        .left(px(3.))
                                        .top(px(7.))
                                        .bottom(px(7.))
                                        .w(px(2.5))
                                        .rounded_full()
                                        .bg(accent),
                                )
                            })
                            .drag_over::<TreeDrag>(move |s, _, _, _| {
                                s.border_t_2().border_color(t.accent)
                            })
                            .on_click(cx.listener(
                                move |this, event: &gpui::ClickEvent, window, cx| {
                                    window.focus(&this.focus);
                                    this.state.selected = Some(id.clone());
                                    if event.click_count() == 2 {
                                        this.launch(&id, false, cx);
                                    } else {
                                        this.focus_project_terminal(&id, window, cx);
                                    }
                                    cx.notify();
                                },
                            ))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(
                                    move |this, event: &gpui::MouseDownEvent, window, cx| {
                                        window.focus(&this.focus);
                                        this.state.selected = Some(menu_item.id().to_owned());
                                        this.menu = Some(ContextMenu {
                                            item: menu_item.clone(),
                                            position: event.position,
                                        });
                                        cx.stop_propagation();
                                        cx.notify();
                                    },
                                ),
                            )
                            .on_drag(
                                TreeDrag {
                                    item,
                                    label: project.name.clone(),
                                    theme: t,
                                },
                                |drag, _, _, cx| cx.new(|_| drag.clone()),
                            )
                            .on_drop(cx.listener(move |this, drag: &TreeDrag, _, cx| {
                                let result = this.state.move_item(
                                    &drag.item,
                                    parent.as_deref(),
                                    Some(&target),
                                );
                                this.changed(result, cx);
                            }))
                            .when(self.modal.is_none() && self.menu.is_none(), |s| {
                                s.tooltip(move |_, cx| cx.new(|_| Tooltip(tip.clone(), t)).into())
                            })
                            .child(indent_guides(depth, t))
                            .child(cli_brand_logo(&project.cli_tool, 17., t))
                            .when(!project.color.is_empty(), |s| {
                                s.child(
                                    div()
                                        .w(px(5.))
                                        .h(px(5.))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .bg(accent),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(px(12.5))
                                    .when(selected, |s| s.font_weight(FontWeight::MEDIUM))
                                    .text_color(if selected { t.text } else { t.text_secondary })
                                    .child(project.name),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .flex_shrink_0()
                                    .when_some(branch, |s, branch| {
                                        s.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(3.))
                                                .max_w(px(68.))
                                                .h(px(17.))
                                                .px(px(5.))
                                                .rounded_full()
                                                .bg(t.green_soft)
                                                .text_color(t.green)
                                                .text_size(px(9.5))
                                                .child(icon(Icon::GitBranch, 9., t.green))
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .whitespace_nowrap()
                                                        .child(branch),
                                                ),
                                        )
                                    })
                                    .when(project.use_herdr, |s| {
                                        let teal: gpui::Hsla = gpui::rgb(0x14b8a6).into();
                                        s.child(
                                            div()
                                                .h(px(15.))
                                                .px(px(4.))
                                                .rounded_full()
                                                .bg(teal.opacity(0.14))
                                                .border_1()
                                                .border_color(teal.opacity(0.35))
                                                .flex()
                                                .items_center()
                                                .font_family("Cascadia Mono")
                                                .text_size(px(8.5))
                                                .text_color(teal)
                                                .child("hc"),
                                        )
                                    })
                                    .when(project.pinned, |s| {
                                        s.child(icon(Icon::Pin, 10.5, t.accent))
                                    })
                                    .when(self.state.open_ids.contains(&project.id), |s| {
                                        let id = project.id.clone();
                                        let (agent_st, sub_count) =
                                            self.project_agent_summary(&id, cx);
                                        let dot_color: gpui::Hsla = match agent_st {
                                            Some(
                                                crate::workspace::agent_monitor::AgentStatus::Idle,
                                            )
                                            | None => t.green,
                                            Some(other) => gpui::rgb(other.color_hex()).into(),
                                        };
                                        let purple: gpui::Hsla = gpui::rgb(0xa78bfa).into();
                                        s.when(sub_count > 0, |s| {
                                            s.child(
                                                div()
                                                    .h(px(16.))
                                                    .px(px(4.))
                                                    .rounded_full()
                                                    .bg(purple.opacity(0.16))
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(2.))
                                                    .text_size(px(9.))
                                                    .text_color(purple)
                                                    .child(icon(Icon::Zap, 8.5, purple))
                                                    .child(format!("{sub_count}")),
                                            )
                                        })
                                        .child(
                                            div()
                                                .id(gpui::SharedString::from(format!(
                                                    "running-{id}"
                                                )))
                                                .w(px(14.))
                                                .h(px(22.))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    div()
                                                        .w(px(7.))
                                                        .h(px(7.))
                                                        .rounded_full()
                                                        .bg(dot_color),
                                                )
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.focus_project_terminal(
                                                            &id, window, cx,
                                                        );
                                                    },
                                                )),
                                        )
                                    })
                                    .when(invalid, |s| {
                                        s.child(icon(Icon::AlertTriangle, 12.5, t.danger))
                                    })
                                    .child(
                                        div()
                                            .id(gpui::SharedString::from(format!(
                                                "proj-run-{}",
                                                project.id
                                            )))
                                            .w(px(22.))
                                            .h(px(22.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .flex_shrink_0()
                                            .rounded(px(6.))
                                            .cursor_pointer()
                                            .opacity(0.)
                                            .group_hover(row_group, |s| s.opacity(0.95))
                                            .hover(move |s| s.bg(t.green.opacity(0.16)))
                                            .active(move |s| s.bg(t.selected))
                                            .child(icon(Icon::Play, 13., t.green))
                                            .tooltip(move |_, cx| {
                                                cx.new(|_| Tooltip("在内置终端启动".into(), t))
                                                    .into()
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.launch_embedded(&ext_id, cx);
                                            })),
                                    ),
                            )
                            .into_any_element(),
                    );
                }
            }
        }
    }

    pub fn render_context_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let item = menu.item.clone();
        let t = self.t();
        let sky: gpui::Hsla = gpui::rgb(0x38bdf8).into();
        let folder_tint = default_folder_color(t.is_dark);
        let blue: gpui::Hsla = gpui::rgb(0x60a5fa).into();
        let cyan: gpui::Hsla = gpui::rgb(0x22d3ee).into();
        let violet: gpui::Hsla = gpui::rgb(0xa78bfa).into();

        let entries: Vec<(&str, &str, Icon, gpui::Hsla)> = match &item {
            ItemId::Project(id) => {
                let teal: gpui::Hsla = gpui::rgb(0x14b8a6).into();
                let mut list = vec![("embedded", "在内置终端启动", Icon::Play, t.green)];
                list.push((
                    "split-right-project",
                    "在右侧分屏中打开",
                    Icon::SplitHorizontal,
                    t.accent,
                ));
                if self.workspace.herdr_bin.is_some() {
                    list.push(("herdr", "以 Herdr 编排模式启动", Icon::Zap, teal));
                }
                list.extend([
                    ("external", "在外部终端打开", Icon::ExternalLink, sky),
                    ("explorer", "在资源管理器中打开", Icon::FolderSearch, folder_tint),
                    (
                        "pin",
                        if self.state.project(id).is_some_and(|p| p.pinned) {
                            "取消置顶"
                        } else {
                            "置顶项目"
                        },
                        Icon::Pin,
                        t.accent,
                    ),
                    ("edit", "编辑项目", Icon::Edit, blue),
                    ("linked-dirs", "关联文件夹…", Icon::Link, cyan),
                    ("clone", "克隆项目", Icon::Copy, cyan),
                    ("move", "移动到分组…", Icon::Move, violet),
                    ("up", "上移", Icon::ArrowUp, t.muted),
                    ("down", "下移", Icon::ArrowDown, t.muted),
                ]);
                if self.state.open_ids.contains(id) {
                    list.push(("closed", "从运行中列表移除", Icon::X, t.muted));
                }
                list.push(("delete", "删除项目…", Icon::Trash, t.danger));
                list
            }
            ItemId::Group(_) => vec![
                ("batch-embedded", "在内置终端打开全部项目", Icon::Play, t.green),
                ("batch", "在外部终端打开全部项目", Icon::ExternalLink, sky),
                ("new-project", "新建子项目", Icon::Plus, t.accent),
                ("new-group", "新建子分组", Icon::FolderPlus, folder_tint),
                ("edit", "编辑分组", Icon::Edit, blue),
                ("move", "移动到分组…", Icon::Move, violet),
                ("up", "上移", Icon::ArrowUp, t.muted),
                ("down", "下移", Icon::ArrowDown, t.muted),
                ("delete", "删除分组…", Icon::Trash, t.danger),
            ],
        };
        Some(
            deferred(
                anchored().position(menu.position).snap_to_window().child(
                    div()
                        .id("context-menu")
                        .w(px(228.))
                        .p(px(5.))
                        .rounded(px(11.))
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.border_strong)
                        .shadow_lg()
                        .occlude()
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.menu = None;
                            cx.notify();
                        }))
                        .children(entries.into_iter().map(|(action, label, mark, tint)| {
                            let item = item.clone();
                            let danger = action == "delete";
                            div()
                                .when(
                                    matches!(action, "pin" | "new-project" | "edit" | "delete"),
                                    |s| {
                                        s.pt(px(4.))
                                            .mt(px(4.))
                                            .border_t_1()
                                            .border_color(t.border_subtle)
                                    },
                                )
                                .child(
                                    button(
                                        format!("menu-{action}"),
                                        "",
                                        if danger {
                                            ButtonStyle::Danger
                                        } else {
                                            ButtonStyle::Ghost
                                        },
                                        t,
                                    )
                                    .w_full()
                                    .justify_start()
                                    .h(px(29.))
                                    .px(px(8.))
                                    .gap(px(9.))
                                    .rounded(px(7.))
                                    .text_color(if danger {
                                        t.danger
                                    } else {
                                        t.text_secondary
                                    })
                                    .child(icon(mark, 13.5, tint))
                                    .child(crate::i18n::tr(label))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.menu = None;
                                        this.menu_action(action, item.clone(), window, cx);
                                    })),
                                )
                        })),
                ),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    pub fn launch_embedded(&mut self, id: &str, cx: &mut Context<Self>) {
        let mode = self.state.settings.default_open_mode;
        self.state.settings.default_open_mode = cm_core::settings::OpenMode::Embedded;
        self.launch(id, false, cx);
        self.state.settings.default_open_mode = mode;
    }

    fn menu_action(
        &mut self,
        action: &str,
        item: ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = item.id().to_owned();
        match action {
            "open" => self.launch(&id, false, cx),
            "external" => self.launch(&id, true, cx),
            "embedded" => self.launch_embedded(&id, cx),
            "split-right-project" => self.launch_project_in_split(&id, cx),
            "herdr" => self.launch_in_herdr(&id, cx),
            "explorer" => {
                if let Some(p) = self.state.project(&id) {
                    let result = cm_pty::external::open_in_explorer(std::path::Path::new(
                        &self.state.path(p),
                    ));
                    self.changed(result, cx);
                }
            }
            "pin" => {
                let result = self.state.pin(&id);
                self.changed(result, cx);
            }
            "edit" => match item {
                ItemId::Project(_) => self.open_project(Some(&id), None, false, window, cx),
                ItemId::Group(_) => self.open_group(Some(&id), None, window, cx),
            },
            "linked-dirs" => self.open_linked_dirs(&id, cx),
            "clone" => self.open_project(Some(&id), None, true, window, cx),
            "new-project" => self.open_project(None, Some(&id), false, window, cx),
            "new-group" => self.open_group(None, Some(&id), window, cx),
            "up" | "down" => {
                let result = self.state.nudge(&item, action == "down");
                self.changed(result, cx);
            }
            "move" => {
                self.modal = Some(Modal::Move(item));
                self.dropdown = None;
                window.focus(&self.focus);
            }
            "delete" => {
                self.modal = Some(Modal::Delete(item));
                self.dropdown = None;
                window.focus(&self.focus);
            }
            "closed" => {
                self.state.open_ids.remove(&id);
                self.workspace.external_ids.remove(&id);
                self.sync_running(cx);
            }
            "batch-embedded" => {
                for id in self.state.descendant_projects(&id) {
                    self.launch_embedded(&id, cx);
                }
            }
            "batch" => {
                for id in self.state.descendant_projects(&id) {
                    self.launch(&id, true, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{HERDR_PANEL_DEFAULT_H, herdr_panel_bounds};

    #[test]
    fn herdr_panel_bounds_protect_projects_tree_and_cap_growth() {
        let (min_std, max_std) = herdr_panel_bounds(768.0);
        assert_eq!(min_std, 84.0);
        assert!(HERDR_PANEL_DEFAULT_H >= min_std && HERDR_PANEL_DEFAULT_H <= max_std);
        assert!(max_std <= 360.0 && max_std >= 340.0);

        let (min_big, max_big) = herdr_panel_bounds(1200.0);
        assert_eq!(min_big, 84.0);
        assert_eq!(max_big, 380.0);

        let (min_tiny, max_tiny) = herdr_panel_bounds(400.0);
        assert_eq!(min_tiny, 84.0);
        assert_eq!(max_tiny, 84.0);
    }
}
