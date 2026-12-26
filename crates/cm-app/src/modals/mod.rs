mod group_modal;
mod file_preview_modal;
mod linked_dirs_modal;
mod palette_modal;
mod project_modal;
mod settings_modal;
mod snippets_modal;

use crate::{
    state::ItemId,
    ui::{
        AppView,
        components::{ButtonStyle, button, icon_button},
        icons::{Icon, cli_brand_style, default_folder_color, icon},
    },
};
use gpui::{
    AnyElement, Bounds, BoxShadow, Context, Pixels, SharedString, Window, anchored, deferred, div,
    hsla, point, prelude::*, px, rgba, size,
};
pub(crate) use group_modal::GroupForm;
pub(crate) use file_preview_modal::FilePreviewState;
pub(crate) use linked_dirs_modal::LinkedDirsState;
pub(crate) use project_modal::ProjectForm;
pub(crate) use settings_modal::SettingsForm;
pub(crate) use snippets_modal::SnippetsModalState;
use std::path::PathBuf;

pub(super) struct ColorTip(&'static str, crate::ui::theme::Theme);
impl gpui::Render for ColorTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(5.))
            .bg(self.1.surface)
            .border_1()
            .border_color(self.1.border_strong)
            .text_color(self.1.text)
            .text_size(px(10.))
            .child(self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseChoice {
    Minimize,
    Exit,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CloseConfirmState {
    pub terminal_count: usize,
    pub running_agents: usize,
    pub choice: CloseChoice,
    pub remember: bool,
}

pub(crate) enum Modal {
    Project(Box<ProjectForm>),
    Group(Box<GroupForm>),
    Settings(Box<SettingsForm>),
    Palette,
    Delete(ItemId),
    Move(ItemId),
    Restore(PathBuf),
    ConfirmClose(CloseConfirmState),
    Update,
    FilePreview(Box<FilePreviewState>),
    Snippets(Box<SnippetsModalState>),
    LinkedDirs(Box<LinkedDirsState>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SelectTarget {
    ProjectGroup,
    ProjectShell,
    GroupParent,
    SettingsShell,
    SettingsExternal,
    SettingsLanguage,
    SettingsUiFont,
    SettingsTermFont,
    SettingsTermFontSize,
    SettingsTermScheme,
    SettingsLineHeight,
    SettingsBgOpacity,
    SettingsBgDarken,
    SettingsSidebarWidth,
}

pub(crate) struct Dropdown {
    anchor: Bounds<Pixels>,
    options: Vec<(String, String)>,
    target: SelectTarget,
    index: usize,
    scroll: gpui::ScrollHandle,
}

impl AppView {
    pub fn show_select(
        &mut self,
        target: SelectTarget,
        fallback_position: gpui::Point<Pixels>,
        options: Vec<(String, String)>,
        current_value: &str,
        cx: &mut Context<Self>,
    ) {
        if self.dropdown.as_ref().is_some_and(|d| d.target == target) {
            self.dropdown = None;
            cx.notify();
            return;
        }
        let anchor = self
            .select_bounds
            .borrow()
            .get(&target)
            .copied()
            .unwrap_or_else(|| Bounds::new(fallback_position, size(px(260.), px(32.))));
        let index = options
            .iter()
            .position(|(v, _)| v == current_value)
            .unwrap_or(0);
        let scroll = gpui::ScrollHandle::new();
        scroll.scroll_to_item(index);
        self.dropdown = Some(Dropdown {
            target,
            anchor,
            options,
            index,
            scroll,
        });
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn select_trigger(
        &self,
        id: &'static str,
        target: SelectTarget,
        label: impl Into<SharedString>,
        leading: Option<AnyElement>,
        options: Vec<(String, String)>,
        current_value: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.t();
        let is_open = self.dropdown.as_ref().is_some_and(|d| d.target == target);
        let bounds_store = self.select_bounds.clone();
        let trigger = button(id, "", ButtonStyle::Secondary, t)
            .w_full()
            .h(px(34.))
            .px(px(10.))
            .gap(px(8.))
            .justify_between()
            .border_1()
            .border_color(if is_open { t.accent } else { t.border })
            .when(is_open, |s| s.bg(t.surface_hover))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when_some(leading, |s, el| s.child(el))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_left()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(crate::i18n::tr_shared(label.into())),
                    ),
            )
            .child(icon(
                Icon::ChevronDown,
                12.5,
                if is_open { t.accent } else { t.muted },
            ))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.show_select(
                        target,
                        event.position,
                        options.clone(),
                        &current_value,
                        cx,
                    );
                }),
            );

        div()
            .w_full()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(rect) = bounds.first().copied() {
                    bounds_store.borrow_mut().insert(target, rect);
                }
            })
            .child(trigger)
            .into_any_element()
    }

    pub fn select_value(&mut self, target: SelectTarget, value: &str, cx: &mut Context<Self>) {
        match (&mut self.modal, target) {
            (Some(Modal::Project(form)), SelectTarget::ProjectGroup) => {
                form.project.group_id = (!value.is_empty()).then(|| value.to_owned())
            }
            (Some(Modal::Project(form)), SelectTarget::ProjectShell) => {
                form.project.shell = value.into()
            }
            (Some(Modal::Group(form)), SelectTarget::GroupParent) => {
                form.group.parent_id = (!value.is_empty()).then(|| value.to_owned())
            }
            (Some(Modal::Settings(form)), SelectTarget::SettingsShell) => {
                form.settings.default_shell = value.into()
            }
            (Some(Modal::Settings(form)), SelectTarget::SettingsExternal) => {
                form.settings.external_terminal = value.into()
            }
            (Some(Modal::Settings(form)), SelectTarget::SettingsLanguage) => {
                form.settings.language = value.into();
                self.sync_theme(cx);
            }
            (Some(Modal::Settings(form)), SelectTarget::SettingsUiFont) => {
                form.settings.ui_font_family = value.into()
            }
            (Some(Modal::Settings(form)), SelectTarget::SettingsTermFont) => {
                form.settings.terminal_font_family = value.into()
            }
            (Some(Modal::Settings(form)), SelectTarget::SettingsTermFontSize) => {
                if let Ok(size) = value.parse::<f32>() {
                    form.settings.terminal_font_size = size.clamp(11.0, 22.0);
                }
            }
            (Some(Modal::Settings(form)), SelectTarget::SettingsTermScheme) => {
                form.settings.terminal_color_scheme = value.into();
                self.sync_theme(cx);
            }
            (Some(Modal::Settings(form)), SelectTarget::SettingsLineHeight) => {
                if let Ok(lh) = value.parse::<f32>() {
                    form.settings.terminal_line_height = lh.clamp(1.0, 2.2);
                }
            }
            (Some(Modal::Settings(form)), SelectTarget::SettingsBgOpacity) => {
                if let Ok(op) = value.parse::<f32>() {
                    form.settings.bg_opacity = op.clamp(0.05, 1.0);
                    self.sync_theme(cx);
                }
            }
            (Some(Modal::Settings(form)), SelectTarget::SettingsBgDarken) => {
                if let Ok(dk) = value.parse::<f32>() {
                    form.settings.bg_darken = dk.clamp(0.0, 0.95);
                    self.sync_theme(cx);
                }
            }
            (Some(Modal::Settings(form)), SelectTarget::SettingsSidebarWidth) => {
                if let Ok(width) = value.parse::<f32>() {
                    form.settings.sidebar_width = width.clamp(220.0, 420.0);
                }
            }
            _ => {}
        }
        self.dropdown = None;
        cx.notify();
    }

    pub fn render_dropdown(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dropdown = self.dropdown.as_ref()?;
        let target = dropdown.target;
        let t = self.t();
        let row_h = 32.0_f32;
        let max_h = 280.0_f32;
        let est_h = (dropdown.options.len() as f32 * row_h + 12.0).min(max_h);
        let viewport = window.viewport_size();
        let popup_w = dropdown
            .anchor
            .size
            .width
            .max(px(156.))
            .min((viewport.width - px(20.)).max(px(156.)));
        let gap = px(4.);
        let margin = px(10.);
        let mut x = dropdown.anchor.left();
        if x + popup_w > viewport.width - margin {
            x = (viewport.width - margin - popup_w).max(margin);
        }
        if x < margin {
            x = margin;
        }
        let below_y = dropdown.anchor.bottom() + gap;
        let y = if below_y + px(est_h) <= viewport.height - margin {
            below_y
        } else {
            let above_y = dropdown.anchor.top() - px(est_h) - gap;
            if above_y >= margin {
                above_y
            } else {
                (viewport.height - margin - px(est_h)).max(margin)
            }
        };
        let folder_tint = default_folder_color(t.is_dark);
        let shell_tint = cli_brand_style("", t.is_dark).accent;
        let sky = t.info;
        let anchor_bounds = dropdown.anchor;
        Some(
            deferred(
                anchored()
                    .position(point(x, y))
                    .snap_to_window()
                    .child(
                        div()
                            .id("select-list")
                            .w(popup_w)
                            .max_h(px(max_h))
                            .overflow_y_scroll()
                            .track_scroll(&dropdown.scroll)
                            .p(px(5.))
                            .rounded(px(10.))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.border_strong)
                            .shadow(vec![
                                BoxShadow {
                                    color: hsla(0., 0., 0., if t.is_dark { 0.52 } else { 0.16 }),
                                    offset: point(px(0.), px(10.)),
                                    blur_radius: px(24.),
                                    spread_radius: px(-4.),
                                },
                                BoxShadow {
                                    color: hsla(0., 0., 0., if t.is_dark { 0.28 } else { 0.08 }),
                                    offset: point(px(0.), px(2.)),
                                    blur_radius: px(6.),
                                    spread_radius: px(0.),
                                },
                            ])
                            .occlude()
                            .on_mouse_down_out(cx.listener(
                                move |this, event: &gpui::MouseDownEvent, _, cx| {
                                    if anchor_bounds.contains(&event.position) {
                                        return;
                                    }
                                    this.dropdown = None;
                                    cx.notify();
                                },
                            ))
                            .children(dropdown.options.iter().enumerate().map(
                                |(index, (value, label))| {
                                    let value = value.clone();
                                    let active = index == dropdown.index;
                                    let (mark, tint) = match target {
                                        SelectTarget::ProjectGroup | SelectTarget::GroupParent => (
                                            Icon::Folder,
                                            if value.is_empty() {
                                                t.muted
                                            } else {
                                                folder_tint
                                            },
                                        ),
                                        SelectTarget::SettingsExternal => {
                                            (Icon::ExternalLink, if active { t.accent } else { sky })
                                        }
                                        SelectTarget::SettingsLanguage => (
                                            Icon::Globe,
                                            if active { t.accent } else { sky },
                                        ),
                                        SelectTarget::SettingsUiFont
                                        | SelectTarget::SettingsTermFont
                                        | SelectTarget::SettingsTermFontSize
                                        | SelectTarget::SettingsLineHeight
                                        | SelectTarget::SettingsBgOpacity
                                        | SelectTarget::SettingsBgDarken => {
                                            (Icon::Sliders, if active { t.accent } else { t.muted })
                                        }
                                        SelectTarget::SettingsTermScheme => (
                                            Icon::Palette,
                                            if active { t.accent } else { sky },
                                        ),
                                        SelectTarget::SettingsSidebarWidth => (
                                            Icon::PanelLeftOpen,
                                            if active { t.accent } else { t.muted },
                                        ),
                                        _ => (Icon::Terminal, shell_tint),
                                    };
                                    let leading = icon(mark, 14., tint).into_any_element();
                                    button(
                                        format!("option-{index}"),
                                        "",
                                        ButtonStyle::Ghost,
                                        t,
                                    )
                                    .w_full()
                                    .h(px(row_h))
                                    .px(px(9.))
                                    .gap(px(10.))
                                    .rounded(px(7.))
                                    .justify_start()
                                    .text_color(if active { t.text } else { t.text_secondary })
                                    .when(active, |s| {
                                        s.bg(t.selected).font_weight(gpui::FontWeight::MEDIUM)
                                    })
                                    .child(leading)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(crate::i18n::tr_cow(label).into_owned()),
                                    )
                                    .when(active, |s| s.child(icon(Icon::Check, 13., t.accent)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.select_value(target, &value, cx)
                                    }))
                                },
                            )),
                    ),
            )
            .with_priority(5)
            .into_any_element(),
        )
    }

    pub fn render_modal(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let modal = self.modal.as_ref()?;
        let t = self.t();
        if matches!(modal, Modal::Palette) {
            return Some(self.render_palette_shell(window, cx));
        }
        if let Modal::Settings(form) = modal {
            return Some(self.render_settings_shell(form, window, cx));
        }
        if let Modal::ConfirmClose(state) = modal {
            return Some(self.render_close_confirm_shell(*state, cx));
        }
        if let Modal::FilePreview(state) = modal {
            return Some(self.render_file_preview_shell(state, window, cx));
        }
        if let Modal::Snippets(state) = modal {
            return Some(self.render_snippets_shell(state, window, cx));
        }
        if let Modal::LinkedDirs(state) = modal {
            return Some(self.render_linked_dirs_shell(state, window, cx));
        }
        let (title, subtitle, content, confirm, width) = match modal {
            Modal::Project(form) => (
                if form.editing {
                    "编辑项目"
                } else if form.cloning {
                    "克隆项目"
                } else {
                    "新建项目"
                },
                "为同一目录配置不同 AI CLI 入口",
                self.render_project_form(form, cx),
                Some("保存项目"),
                620.,
            ),
            Modal::Group(form) => (
                if form.editing {
                    "编辑分组"
                } else {
                    "新建分组"
                },
                "组织项目，并为子项目绑定默认目录",
                self.render_group_form(form, cx),
                Some("保存分组"),
                540.,
            ),
            Modal::Settings(_) | Modal::Palette | Modal::Snippets(_) | Modal::LinkedDirs(_) => {
                unreachable!()
            }
            Modal::FilePreview(_) => unreachable!(),
            Modal::Delete(item) => {
                let (name, message) = match item {
                    ItemId::Project(id) => (
                        self.state
                            .project(id)
                            .map(|p| p.name.clone())
                            .unwrap_or_default(),
                        "只删除项目入口，不会删除磁盘上的文件。",
                    ),
                    ItemId::Group(id) => (
                        self.state
                            .groups
                            .iter()
                            .find(|g| &g.id == id)
                            .map(|g| g.name.clone())
                            .unwrap_or_default(),
                        "子项目与子分组将安全保留至父级，磁盘目录不受影响。",
                    ),
                };
                (
                    "确认删除",
                    "",
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(match crate::i18n::current_locale() {
                            crate::i18n::Locale::En => format!("Delete \"{name}\"?"),
                            crate::i18n::Locale::ZhTw => format!("刪除「{name}」？"),
                            crate::i18n::Locale::Ja => format!("「{name}」を削除しますか？"),
                            crate::i18n::Locale::ZhCn => format!("删除“{name}”？"),
                        })
                        .child(div().text_color(t.muted).child(crate::i18n::tr(message)))
                        .into_any_element(),
                    Some("确认删除"),
                    460.,
                )
            }
            Modal::Move(item) => {
                let options = self.state.group_options(match item {
                    ItemId::Group(id) => Some(id.as_str()),
                    _ => None,
                });
                let item = item.clone();
                (
                    "移动到分组",
                    "选择目标分组；原有项目配置保持不变",
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .children(options.into_iter().enumerate().map(|(i, (id, label))| {
                            let item = item.clone();
                            button(format!("move-{i}"), "", ButtonStyle::Secondary, t)
                                .justify_start()
                                .child(icon(Icon::Folder, 13., t.muted))
                                .child(crate::i18n::tr_cow(&label).into_owned())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let result = this.state.move_item(
                                        &item,
                                        if id.is_empty() { None } else { Some(&id) },
                                        None,
                                    );
                                    if result.is_ok() {
                                        this.close_modal(window, cx);
                                    }
                                    this.changed(result, cx);
                                }))
                        }))
                        .into_any_element(),
                    None,
                    460.,
                )
            }
            Modal::Restore(path) => (
                "恢复 JSON 备份",
                "恢复将替换当前的所有项目与分组",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_color(t.danger)
                            .child(crate::i18n::tr(
                                "继续前请确认已导出当前数据。恢复失败会保留当前工作区。",
                            )),
                    )
                    .child(
                        div()
                            .p(px(10.))
                            .rounded(px(7.))
                            .bg(t.input_bg)
                            .border_1()
                            .border_color(t.border_subtle)
                            .text_size(px(11.5))
                            .child(path.display().to_string()),
                    )
                    .into_any_element(),
                Some("替换并恢复"),
                500.,
            ),
            Modal::ConfirmClose(_) => unreachable!(),
            Modal::Update => {
                let running_terminals = self.running_terminal_count(cx);
                let running_agents = self.active_running_agent_count(cx);
                let amber = t.amber;
                let locale = crate::i18n::current_locale();
                match self.update_state.clone() {
                    crate::updater::UpdateState::Available(info) => {
                        let html_url = info.html_url.clone();
                        let has_installer = info.installer_url.is_some();
                        let size_label = info
                            .installer_size
                            .map(crate::updater::format_bytes);
                        let body = div()
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .px(px(8.))
                                                    .py(px(3.))
                                                    .rounded_full()
                                                    .bg(t.pane_header)
                                                    .text_size(px(11.))
                                                    .text_color(t.muted)
                                                    .child(format!(
                                                        "v{}",
                                                        crate::updater::CURRENT_VERSION
                                                    )),
                                            )
                                            .child(div().text_color(t.muted).child("→"))
                                            .child(
                                                div()
                                                    .px(px(8.))
                                                    .py(px(3.))
                                                    .rounded_full()
                                                    .bg(t.accent.opacity(0.16))
                                                    .text_size(px(11.))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(t.accent)
                                                    .child(format!("v{}", info.version)),
                                            )
                                            .when_some(size_label, |s, sz| {
                                                s.child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(t.muted)
                                                        .child(sz),
                                                )
                                            }),
                                    )
                                    .child(
                                        button(
                                            "open-release-page",
                                            "在 GitHub 查看",
                                            ButtonStyle::Ghost,
                                            t,
                                        )
                                        .h(px(26.))
                                        .px(px(8.))
                                        .text_size(px(11.))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Err(err) = crate::ui::open_external_target(&html_url) {
                                                this.message(Err(err), cx);
                                            }
                                        })),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.text_secondary)
                                    .child(crate::i18n::tr("简要更新日志")),
                            )
                            .child(
                                div()
                                    .id("update-notes")
                                    .max_h(px(210.))
                                    .overflow_y_scroll()
                                    .p(px(12.))
                                    .rounded(px(8.))
                                    .bg(t.input_bg)
                                    .border_1()
                                    .border_color(t.border_subtle)
                                    .text_size(px(12.))
                                    .text_color(t.text_secondary)
                                    .child(info.notes),
                            )
                            .when(running_terminals > 0, |s| {
                                let hint = if running_agents > 0 {
                                    match locale {
                                        crate::i18n::Locale::En => format!(
                                            "{running_terminals} terminals running ({running_agents} active agents). Downloading won't interrupt sessions; installation requires your confirmation."
                                        ),
                                        crate::i18n::Locale::ZhTw => format!(
                                            "目前有 {running_terminals} 個終端機執行中（含 {running_agents} 個活躍智慧體）。下載過程不會中斷工作階段，完成後會再次提醒確認安裝。"
                                        ),
                                        crate::i18n::Locale::Ja => format!(
                                            "{running_terminals} 個のターミナル（{running_agents} 個のエージェント）が稼働中です。ダウンロード中は中断されず、完了後に確認を求めます。"
                                        ),
                                        crate::i18n::Locale::ZhCn => format!(
                                            "当前有 {running_terminals} 个终端运行中（含 {running_agents} 个活跃智能体）。下载过程不会中断会话，完成后会再次提醒你确认安装。"
                                        ),
                                    }
                                } else {
                                    match locale {
                                        crate::i18n::Locale::En => format!(
                                            "{running_terminals} terminals running. Downloading won't interrupt sessions; installation requires your manual confirmation."
                                        ),
                                        crate::i18n::Locale::ZhTw => format!(
                                            "目前有 {running_terminals} 個終端機執行中。下載過程不會中斷工作階段，完成後由您手動確認再安裝。"
                                        ),
                                        crate::i18n::Locale::Ja => format!(
                                            "{running_terminals} 個のターミナルが稼働中です。ダウンロード中は中断されず、完了後に手動確認してからインストールします。"
                                        ),
                                        crate::i18n::Locale::ZhCn => format!(
                                            "当前有 {running_terminals} 个终端运行中。下载过程不会中断会话，完成后会由你手动确认再安装。"
                                        ),
                                    }
                                };
                                s.child(
                                    div()
                                        .p(px(10.))
                                        .rounded(px(8.))
                                        .bg(amber.opacity(0.10))
                                        .border_1()
                                        .border_color(amber.opacity(0.32))
                                        .flex()
                                        .items_start()
                                        .gap(px(8.))
                                        .text_size(px(11.5))
                                        .text_color(amber)
                                        .child(icon(Icon::AlertTriangle, 14., amber))
                                        .child(div().flex_1().min_w_0().child(hint)),
                                )
                            })
                            .child(
                                div()
                                    .pt(px(4.))
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .gap(px(8.))
                                    .child(
                                        button("update-later", "稍后再说", ButtonStyle::Secondary, t)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.close_modal(window, cx);
                                            })),
                                    )
                                    .when(has_installer, |s| {
                                        s.child(
                                            button(
                                                "update-start-download",
                                                "下载更新",
                                                ButtonStyle::Primary,
                                                t,
                                            )
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.start_download_update(cx);
                                            })),
                                        )
                                    }),
                            )
                            .into_any_element();
                        (
                            "发现 CliDeck 新版本",
                            "先下载安装包，下载完成后由你确认再执行安装",
                            body,
                            None,
                            540.,
                        )
                    }
                    crate::updater::UpdateState::Downloading { info, progress } => {
                        let frac = progress.fraction().unwrap_or(0.0);
                        let pct_text = progress
                            .percent()
                            .map(|p| format!("{p}%"))
                            .unwrap_or_else(|| crate::i18n::tr("下载中…").into());
                        let bytes_text = match progress.total_bytes {
                            Some(total) => format!(
                                "{} / {}",
                                crate::updater::format_bytes(progress.downloaded_bytes),
                                crate::updater::format_bytes(total)
                            ),
                            None => crate::updater::format_bytes(progress.downloaded_bytes),
                        };
                        let speed_text = if progress.speed_bps > 0 {
                            format!("{}/s", crate::updater::format_bytes(progress.speed_bps))
                        } else {
                            crate::i18n::tr("正在连接服务器…").into()
                        };
                        let dl_title = match locale {
                            crate::i18n::Locale::En => {
                                format!("Downloading CliDeck v{} installer…", info.version)
                            }
                            crate::i18n::Locale::ZhTw => {
                                format!("正在下載 CliDeck v{} 安裝包…", info.version)
                            }
                            crate::i18n::Locale::Ja => {
                                format!("CliDeck v{} インストーラーをダウンロード中…", info.version)
                            }
                            crate::i18n::Locale::ZhCn => {
                                format!("正在下载 CliDeck v{} 安装包…", info.version)
                            }
                        };
                        let body = div()
                            .flex()
                            .flex_col()
                            .gap(px(14.))
                            .child(
                                div()
                                    .p(px(14.))
                                    .rounded(px(10.))
                                    .bg(t.input_bg)
                                    .border_1()
                                    .border_color(t.border_subtle)
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(t.text)
                                                    .child(dl_title),
                                            )
                                            .child(
                                                div()
                                                    .font_family("Cascadia Mono")
                                                    .text_size(px(12.5))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(t.accent)
                                                    .child(pct_text),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(8.))
                                            .rounded_full()
                                            .bg(t.surface)
                                            .border_1()
                                            .border_color(t.border_subtle)
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(gpui::relative(frac.max(0.02)))
                                                    .rounded_full()
                                                    .bg(t.accent),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .text_size(px(11.))
                                            .text_color(t.muted)
                                            .child(bytes_text)
                                            .child(speed_text),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(t.muted)
                                    .child(crate::i18n::tr("下载过程完全在后台进行，不会影响当前运行中的终端与智能体；下载完成后会提示你确认安装。")),
                            )
                            .child(
                                div()
                                    .pt(px(4.))
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .gap(px(8.))
                                    .child(
                                        button("update-cancel-dl", "取消下载", ButtonStyle::Ghost, t)
                                            .text_color(t.danger)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.cancel_download_update(cx);
                                            })),
                                    )
                                    .child(
                                        button(
                                            "update-bg-dl",
                                            "后台继续下载",
                                            ButtonStyle::Secondary,
                                            t,
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.close_modal(window, cx);
                                        })),
                                    ),
                            )
                            .into_any_element();
                        (
                            "正在下载更新",
                            "你可以关闭此窗口继续工作，右下角会实时显示下载进度",
                            body,
                            None,
                            500.,
                        )
                    }
                    crate::updater::UpdateState::ReadyToInstall {
                        info,
                        installer_path,
                    } => {
                        let folder = installer_path
                            .parent()
                            .map(std::path::Path::to_path_buf)
                            .unwrap_or_else(|| installer_path.clone());
                        let body = div()
                            .flex()
                            .flex_col()
                            .gap(px(13.))
                            .child(
                                div()
                                    .p(px(12.))
                                    .rounded(px(9.))
                                    .bg(t.green.opacity(0.11))
                                    .border_1()
                                    .border_color(t.green.opacity(0.32))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .text_size(px(12.5))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(t.green)
                                            .child(icon(Icon::Check, 15., t.green))
                                            .child(match locale {
                                                crate::i18n::Locale::En => format!(
                                                    "CliDeck v{} installer ready",
                                                    info.version
                                                ),
                                                crate::i18n::Locale::ZhTw => format!(
                                                    "CliDeck v{} 安裝包已下載完成",
                                                    info.version
                                                ),
                                                crate::i18n::Locale::Ja => format!(
                                                    "CliDeck v{} のダウンロードが完了しました",
                                                    info.version
                                                ),
                                                crate::i18n::Locale::ZhCn => format!(
                                                    "CliDeck v{} 安装包已下载完成",
                                                    info.version
                                                ),
                                            }),
                                    )
                                    .child(
                                        button(
                                            "update-open-folder",
                                            "打开所在目录",
                                            ButtonStyle::Ghost,
                                            t,
                                        )
                                        .h(px(26.))
                                        .px(px(8.))
                                        .text_size(px(11.))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.open_explorer(folder.clone(), cx);
                                        })),
                                    ),
                            )
                            .when(running_terminals > 0, |s| {
                                let title_warn = if running_agents > 0 {
                                    match locale {
                                        crate::i18n::Locale::En => format!(
                                            "{running_terminals} running terminals ({running_agents} active agents)"
                                        ),
                                        crate::i18n::Locale::ZhTw => format!(
                                            "偵測到 {running_terminals} 個終端機執行中（含 {running_agents} 個活躍智慧體）"
                                        ),
                                        crate::i18n::Locale::Ja => format!(
                                            "{running_terminals} 個のターミナル（{running_agents} 個の稼働中エージェント）を検出"
                                        ),
                                        crate::i18n::Locale::ZhCn => format!(
                                            "检测到 {running_terminals} 个终端运行中（含 {running_agents} 个活跃智能体）"
                                        ),
                                    }
                                } else {
                                    match locale {
                                        crate::i18n::Locale::En => format!(
                                            "{running_terminals} running terminal sessions detected"
                                        ),
                                        crate::i18n::Locale::ZhTw => format!(
                                            "偵測到 {running_terminals} 個執行中的終端機工作階段"
                                        ),
                                        crate::i18n::Locale::Ja => format!(
                                            "{running_terminals} 個の稼働中ターミナルセッションを検出"
                                        ),
                                        crate::i18n::Locale::ZhCn => format!(
                                            "检测到 {running_terminals} 个运行中的终端会话"
                                        ),
                                    }
                                };
                                s.child(
                                    div()
                                        .p(px(12.))
                                        .rounded(px(9.))
                                        .bg(amber.opacity(0.11))
                                        .border_1()
                                        .border_color(amber.opacity(0.4))
                                        .flex()
                                        .items_start()
                                        .gap(px(10.))
                                        .child(icon(Icon::AlertTriangle, 16., amber))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap(px(4.))
                                                .child(
                                                    div()
                                                        .text_size(px(12.5))
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(amber)
                                                        .child(title_warn),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .text_color(t.text_secondary)
                                                        .child(crate::i18n::tr("现在安装会关闭 CliDeck 并结束所有本地内置终端（Herdr 编排会话在后台保持存活）。强烈建议等当前 Codex / Claude 任务结束后再点击右下角安装。")),
                                                ),
                                        ),
                                )
                            })
                            .when(running_terminals == 0, |s| {
                                s.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(t.text_secondary)
                                        .child(crate::i18n::tr("当前无活跃终端，点击下方按钮将安全退出 CliDeck 并启动安装向导覆盖升级，原有项目与设置不受影响。")),
                                )
                            })
                            .child(
                                div()
                                    .pt(px(4.))
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .gap(px(8.))
                                    .child(
                                        button(
                                            "update-install-later",
                                            if running_terminals > 0 {
                                                "稍后安装（保留当前会话）"
                                            } else {
                                                "稍后安装"
                                            },
                                            ButtonStyle::Secondary,
                                            t,
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.close_modal(window, cx);
                                        })),
                                    )
                                    .child(
                                        button(
                                            "update-install-now",
                                            if running_terminals > 0 {
                                                "仍要结束会话并安装"
                                            } else {
                                                "立即退出并安装"
                                            },
                                            if running_terminals > 0 {
                                                ButtonStyle::Danger
                                            } else {
                                                ButtonStyle::Primary
                                            },
                                            t,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.install_downloaded_update(cx);
                                        })),
                                    ),
                            )
                            .into_any_element();
                        (
                            "更新已就绪",
                            if running_terminals > 0 {
                                "请确认是否中断当前终端会话并安装更新"
                            } else {
                                "确认后将退出程序并启动安装向导"
                            },
                            body,
                            None,
                            520.,
                        )
                    }
                    _ => (
                        "软件更新",
                        "",
                        div()
                            .text_color(t.muted)
                            .child(match locale {
                                crate::i18n::Locale::En => format!(
                                    "Already up to date (v{})",
                                    crate::updater::CURRENT_VERSION
                                ),
                                crate::i18n::Locale::ZhTw => format!(
                                    "目前已是最新版本 v{}",
                                    crate::updater::CURRENT_VERSION
                                ),
                                crate::i18n::Locale::Ja => format!(
                                    "最新バージョン v{} を使用中です",
                                    crate::updater::CURRENT_VERSION
                                ),
                                crate::i18n::Locale::ZhCn => format!(
                                    "当前已是最新版本 v{}",
                                    crate::updater::CURRENT_VERSION
                                ),
                            })
                            .into_any_element(),
                        None,
                        420.,
                    ),
                }
            }
        };
        let height = (f32::from(window.viewport_size().height) - 48.).max(300.);
        let viewport_width = (f32::from(window.viewport_size().width) - 40.).max(300.);
        Some(
            div()
                .absolute()
                .inset_0()
                .bg(rgba(if t.is_dark { 0x00000099 } else { 0x0000004d }))
                .flex()
                .items_center()
                .justify_center()
                .occlude()
                .child(
                    div()
                        .id("modal-panel")
                        .w(px((width as f32).min(viewport_width)))
                        .max_h(px(height))
                        .flex()
                        .flex_col()
                        .rounded(px(12.))
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.border_strong)
                        .shadow_lg()
                        .overflow_hidden()
                        .occlude()
                        .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                            if this.dropdown.is_none() {
                                this.close_modal(window, cx);
                            }
                        }))
                        .child(
                            div()
                                .flex_shrink_0()
                                .px(px(24.))
                                .pt(px(20.))
                                .pb(px(15.))
                                .border_b_1()
                                .border_color(t.border_subtle)
                                .flex()
                                .items_start()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.))
                                        .child(
                                            div()
                                                .text_size(px(16.))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .child(crate::i18n::tr(title)),
                                        )
                                        .when(!subtitle.is_empty(), |s| {
                                            s.child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(t.muted)
                                                    .child(crate::i18n::tr(subtitle)),
                                            )
                                        }),
                                )
                                .child(icon_button("close-modal", Icon::X, "关闭", t).on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.close_modal(window, cx)
                                    }),
                                )),
                        )
                        .child(
                            div()
                                .id("modal-body")
                                .flex_1()
                                .w_full()
                                .min_w_0()
                                .min_h_0()
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .p(px(24.))
                                .child(content),
                        )
                        .when_some(self.notice.clone(), |s, (message, error)| {
                            s.child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(24.))
                                    .pb(px(12.))
                                    .text_size(px(12.))
                                    .text_color(if error { t.danger } else { t.green })
                                    .child(message),
                            )
                        })
                        .when_some(confirm, |s, label| {
                            s.child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .justify_end()
                                    .gap(px(8.))
                                    .px(px(20.))
                                    .py(px(14.))
                                    .bg(t.pane_header)
                                    .border_t_1()
                                    .border_color(t.border_subtle)
                                    .child(
                                        button("cancel-modal", "取消", ButtonStyle::Secondary, t)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.close_modal(window, cx)
                                            })),
                                    )
                                    .child(
                                        button(
                                            "confirm-modal",
                                            label,
                                            if matches!(
                                                self.modal,
                                                Some(
                                                    Modal::Delete(_)
                                                        | Modal::Restore(_)
                                                        | Modal::ConfirmClose(CloseConfirmState {
                                                            choice: CloseChoice::Exit,
                                                            ..
                                                        })
                                                )
                                            ) {
                                                ButtonStyle::Danger
                                            } else {
                                                ButtonStyle::Primary
                                            },
                                            t,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.confirm_current(false, window, cx)
                                            }),
                                        ),
                                    ),
                            )
                        }),
                )
                .into_any_element(),
        )
    }

    fn render_close_confirm_shell(
        &self,
        state: CloseConfirmState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.t();
        let amber = t.amber;
        let locale = crate::i18n::current_locale();
        let title_text = if state.running_agents > 0 {
            let n = state.running_agents;
            match locale {
                crate::i18n::Locale::En => format!("{n} active agents running — close anyway?"),
                crate::i18n::Locale::ZhTw => format!("有 {n} 個智慧體執行中，確定關閉？"),
                crate::i18n::Locale::Ja => format!("{n} 個のエージェントが稼働中です。閉じますか？"),
                crate::i18n::Locale::ZhCn => format!("有 {n} 个智能体运行中，确定关闭？"),
            }
        } else if state.terminal_count > 0 {
            let n = state.terminal_count;
            match locale {
                crate::i18n::Locale::En => format!("{n} active terminals — close anyway?"),
                crate::i18n::Locale::ZhTw => format!("有 {n} 個活躍終端機，確定關閉？"),
                crate::i18n::Locale::Ja => format!("{n} 個のターミナルが開いています。閉じますか？"),
                crate::i18n::Locale::ZhCn => format!("有 {n} 个活跃终端，确定关闭？"),
            }
        } else {
            crate::i18n::tr("点击关闭按钮时执行：").to_owned()
        };
        let radio_row = |id: &'static str, choice: CloseChoice, label: &'static str| {
            let active = state.choice == choice;
            let ring_color = if choice == CloseChoice::Exit && active {
                t.danger
            } else if active {
                t.accent
            } else {
                t.border_strong
            };
            div()
                .id(id)
                .h(px(28.))
                .px(px(6.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_hover))
                .flex()
                .items_center()
                .gap(px(8.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(Modal::ConfirmClose(st)) = &mut this.modal {
                        st.choice = choice;
                    }
                    cx.notify();
                }))
                .child(
                    div()
                        .w(px(14.))
                        .h(px(14.))
                        .rounded_full()
                        .flex_shrink_0()
                        .border_1()
                        .border_color(ring_color)
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(active, |s| {
                            s.child(div().w(px(7.)).h(px(7.)).rounded_full().bg(ring_color))
                        }),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(if active { t.text } else { t.text_secondary })
                        .child(crate::i18n::tr(label)),
                )
        };

        div()
            .absolute()
            .inset_0()
            .bg(rgba(if t.is_dark { 0x00000080 } else { 0x00000040 }))
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .child(
                div()
                    .id("close-confirm-panel")
                    .w(px(368.))
                    .p(px(16.))
                    .rounded(px(11.))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.border_strong)
                    .shadow_lg()
                    .occlude()
                    .flex()
                    .flex_col()
                    .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                        this.close_modal(window, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(icon(Icon::AlertTriangle, 15., amber))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(13.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .child(title_text),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(10.))
                            .ml(px(18.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(radio_row(
                                "close-opt-minimize",
                                CloseChoice::Minimize,
                                "最小化到任务栏",
                            ))
                            .child(radio_row(
                                "close-opt-exit",
                                CloseChoice::Exit,
                                "退出程序",
                            )),
                    )
                    .child(
                        div()
                            .mt(px(14.))
                            .pt(px(10.))
                            .border_t_1()
                            .border_color(t.border_subtle)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                div()
                                    .id("close-remember")
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(Modal::ConfirmClose(st)) = &mut this.modal {
                                            st.remember = !st.remember;
                                        }
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .w(px(13.))
                                            .h(px(13.))
                                            .rounded(px(3.5))
                                            .border_1()
                                            .border_color(if state.remember {
                                                t.accent
                                            } else {
                                                t.border_strong
                                            })
                                            .bg(if state.remember {
                                                t.accent
                                            } else {
                                                t.input_bg
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .when(state.remember, |s| {
                                                s.child(icon(Icon::Check, 9.5, t.accent_fg))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(t.muted)
                                            .child(crate::i18n::tr("记住选择")),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        button("cancel-close", "取消", ButtonStyle::Secondary, t)
                                            .h(px(27.))
                                            .px(px(10.))
                                            .text_size(px(11.5))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.close_modal(window, cx);
                                            })),
                                    )
                                    .child(
                                        button(
                                            "confirm-close",
                                            if state.choice == CloseChoice::Exit {
                                                "退出"
                                            } else {
                                                "确定"
                                            },
                                            if state.choice == CloseChoice::Exit {
                                                ButtonStyle::Danger
                                            } else {
                                                ButtonStyle::Primary
                                            },
                                            t,
                                        )
                                        .h(px(27.))
                                        .px(px(12.))
                                        .text_size(px(11.5))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.confirm_current(false, window, cx);
                                        })),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub fn confirm_current(&mut self, external: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if let Some(dropdown) = self.dropdown.take() {
            if let Some((value, _)) = dropdown.options.get(dropdown.index) {
                self.select_value(dropdown.target, value, cx);
            }
            return;
        }
        if self.any_input_composing(cx) {
            return;
        }
        match &self.modal {
            Some(Modal::Project(_)) => self.save_project_form(window, cx),
            Some(Modal::Group(_)) => self.save_group_form(window, cx),
            Some(Modal::Settings(_)) => self.save_settings_form(window, cx),
            Some(Modal::LinkedDirs(_)) => self.save_linked_dirs_modal(window, cx),
            Some(Modal::Palette) => self.execute_palette(external, window, cx),
            Some(Modal::Delete(item)) => {
                let item = item.clone();
                let result = self.state.delete(&item);
                if result.is_ok() {
                    self.close_modal(window, cx);
                }
                self.changed(result, cx);
            }
            Some(Modal::Restore(path)) => {
                let path = path.clone();
                self.close_modal(window, cx);
                self.database_job(
                    move |db| {
                        let json = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
                        db.import_json(&json).map_err(|e| e.to_string())?;
                        Ok("JSON 备份已恢复".into())
                    },
                    cx,
                );
            }
            Some(Modal::ConfirmClose(state)) => {
                let state = *state;
                if state.remember {
                    let mut next = self.state.settings.clone();
                    next.close_action = match state.choice {
                        CloseChoice::Minimize => "minimize".into(),
                        CloseChoice::Exit => "exit".into(),
                    };
                    let _ = self.state.save_settings(next);
                }
                match state.choice {
                    CloseChoice::Minimize => {
                        self.close_modal(window, cx);
                        window.minimize_window();
                        self.message(
                            Ok("已最小化到任务栏（按 Ctrl+Shift+Q 可彻底退出）".into()),
                            cx,
                        );
                    }
                    CloseChoice::Exit => {
                        self.force_quit = true;
                        self.modal = None;
                        self.shutdown_terminals(cx);
                        cx.quit();
                    }
                }
            }
            Some(Modal::Update) => match &self.update_state {
                crate::updater::UpdateState::Available(_) => self.start_download_update(cx),
                crate::updater::UpdateState::ReadyToInstall { .. }
                    if self.running_terminal_count(cx) == 0 =>
                {
                    self.install_downloaded_update(cx);
                }
                _ => {}
            },
            Some(Modal::Move(_)) => {}
            Some(Modal::FilePreview(_)) => {}
            Some(Modal::Snippets(state)) => {
                if let Some(draft) = &state.editing {
                    let in_content = draft.content.read(cx).focus.is_focused(window);
                    if !in_content {
                        self.save_snippet_draft(window, cx);
                    }
                }
            }
            None => {
                if let Some(id) = self.state.selected.clone() {
                    self.launch(&id, external, cx);
                }
            }
        }
    }

    fn any_input_composing(&self, cx: &Context<Self>) -> bool {
        self.search.read(cx).composing()
            || self.palette_search.read(cx).composing()
            || match &self.modal {
                Some(Modal::Project(f)) => [&f.name, &f.path, &f.cli, &f.args, &f.command, &f.env]
                    .iter()
                    .any(|e| e.read(cx).composing()),
                Some(Modal::Group(f)) => [&f.name, &f.path].iter().any(|e| e.read(cx).composing()),
                Some(Modal::Snippets(form)) => form.editing.as_ref().is_some_and(|draft| {
                    [&draft.title, &draft.category, &draft.content]
                        .iter()
                        .any(|input| input.read(cx).composing())
                }),
                _ => false,
            }
    }

    pub fn navigate(&mut self, direction: isize, cx: &mut Context<Self>) {
        if self.any_input_composing(cx) {
            return;
        }
        if let Some(dropdown) = &mut self.dropdown {
            let count = dropdown.options.len();
            if count > 0 {
                dropdown.index =
                    (dropdown.index as isize + direction).rem_euclid(count as isize) as usize;
                dropdown.scroll.scroll_to_item(dropdown.index);
            }
            cx.notify();
            return;
        }
        if matches!(self.modal, Some(Modal::Palette)) {
            let entries = self.palette_entries(cx);
            let count = entries.len();
            if count > 0 {
                self.palette_index =
                    (self.palette_index as isize + direction).rem_euclid(count as isize) as usize;
                let has_projects = entries.iter().any(|entry| !entry.id.starts_with('@'));
                let row = self.palette_index
                    + 1
                    + usize::from(
                        has_projects && entries[self.palette_index].id.starts_with('@'),
                    );
                self.palette_scroll.scroll_to_item(row);
            }
            cx.notify();
        }
    }
}
