mod group_modal;
mod palette_modal;
mod project_modal;
mod settings_modal;

use crate::{
    state::ItemId,
    ui::{
        AppView,
        components::{ButtonStyle, button, icon_button},
        icons::{Icon, cli_icon_for, icon},
    },
};
use gpui::{
    AnyElement, Context, Pixels, Point, Window, anchored, deferred, div, prelude::*, px, rgba,
};
pub(crate) use group_modal::GroupForm;
pub(crate) use project_modal::ProjectForm;
pub(crate) use settings_modal::{SettingsForm, SettingsTab};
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
}

#[derive(Clone, Copy)]
pub(crate) enum SelectTarget {
    ProjectGroup,
    ProjectCli,
    ProjectShell,
    GroupParent,
    SettingsShell,
    SettingsExternal,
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
    position: Point<Pixels>,
    options: Vec<(String, String)>,
    target: SelectTarget,
    index: usize,
}

impl AppView {
    pub fn show_select(
        &mut self,
        target: SelectTarget,
        position: Point<Pixels>,
        options: Vec<(String, String)>,
        current_value: &str,
        cx: &mut Context<Self>,
    ) {
        let index = options
            .iter()
            .position(|(v, _)| v == current_value)
            .unwrap_or(0);
        self.dropdown = Some(Dropdown {
            target,
            position,
            options,
            index,
        });
        cx.notify();
    }

    pub fn select_value(&mut self, target: SelectTarget, value: &str, cx: &mut Context<Self>) {
        match (&mut self.modal, target) {
            (Some(Modal::Project(form)), SelectTarget::ProjectGroup) => {
                form.project.group_id = (!value.is_empty()).then(|| value.to_owned())
            }
            (Some(Modal::Project(form)), SelectTarget::ProjectCli) => {
                form.custom_cli = value == "__custom";
                if !form.custom_cli {
                    form.cli.update(cx, |input, cx| input.set(value, cx));
                }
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

    pub fn render_dropdown(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dropdown = self.dropdown.as_ref()?;
        let target = dropdown.target;
        let t = self.t();
        Some(
            deferred(
                anchored()
                    .position(dropdown.position)
                    .snap_to_window()
                    .child(
                        div()
                            .id("select-list")
                            .w(px(300.))
                            .max_h(px(280.))
                            .overflow_y_scroll()
                            .p(px(5.))
                            .rounded(px(10.))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.border_strong)
                            .shadow_lg()
                            .occlude()
                            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                                this.dropdown = None;
                                cx.notify();
                            }))
                            .children(dropdown.options.iter().enumerate().map(
                                |(index, (value, label))| {
                                    let value = value.clone();
                                    let active = index == dropdown.index;
                                    button(
                                        format!("option-{index}"),
                                        "",
                                        ButtonStyle::Ghost,
                                        t,
                                    )
                                    .w_full()
                                    .h(px(30.))
                                    .justify_start()
                                    .text_color(if active { t.text } else { t.text_secondary })
                                    .when(active, |s| s.bg(t.selected))
                                    .child(icon(
                                        match target {
                                            SelectTarget::ProjectCli => cli_icon_for(&value),
                                            SelectTarget::ProjectGroup
                                            | SelectTarget::GroupParent => Icon::Folder,
                                            SelectTarget::SettingsExternal => Icon::ExternalLink,
                                            SelectTarget::SettingsUiFont
                                            | SelectTarget::SettingsTermFont
                                            | SelectTarget::SettingsTermFontSize => Icon::Sliders,
                                            SelectTarget::SettingsSidebarWidth => {
                                                Icon::PanelLeftOpen
                                            }
                                            _ => Icon::Terminal,
                                        },
                                        13.,
                                        if active { t.accent } else { t.muted },
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(label.clone()),
                                    )
                                    .when(active, |s| s.child(icon(Icon::Check, 12., t.accent)))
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
            Modal::Settings(_) | Modal::Palette => unreachable!(),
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
                        .child(format!("删除“{name}”？"))
                        .child(div().text_color(t.muted).child(message))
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
                                .child(label)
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
                            .child("继续前请确认已导出当前数据。恢复失败会保留当前工作区。"),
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
                let (info_opt, downloading) = match &self.update_state {
                    crate::updater::UpdateState::Available(info) => (Some(info.clone()), false),
                    crate::updater::UpdateState::Downloading(info) => (Some(info.clone()), true),
                    _ => (None, false),
                };
                if let Some(info) = info_opt {
                    let html_url = info.html_url.clone();
                    let has_installer = info.installer_url.is_some();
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
                                        ),
                                )
                                .child(
                                    button("open-release-page", "在 GitHub 查看", ButtonStyle::Ghost, t)
                                        .h(px(26.))
                                        .px(px(8.))
                                        .text_size(px(11.))
                                        .on_click(cx.listener(move |_, _, _, _| {
                                            let _ = std::process::Command::new("cmd")
                                                .args(["/C", "start", "", &html_url])
                                                .spawn();
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(t.text_secondary)
                                .child("简要更新日志"),
                        )
                        .child(
                            div()
                                .id("update-notes")
                                .max_h(px(220.))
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
                        .when(downloading, |s| {
                            s.child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(t.accent)
                                    .child("正在后台下载安装包，下载完成后将自动启动安装向导…"),
                            )
                        })
                        .into_any_element();
                    (
                        "发现 CliDeck 新版本",
                        "点击下方按钮可直接下载安装包并升级",
                        body,
                        if downloading {
                            None
                        } else if has_installer {
                            Some("下载并安装更新")
                        } else {
                            None
                        },
                        520.,
                    )
                } else {
                    (
                        "软件更新",
                        "",
                        div()
                            .text_color(t.muted)
                            .child(format!(
                                "当前已是最新版本 v{}",
                                crate::updater::CURRENT_VERSION
                            ))
                            .into_any_element(),
                        None,
                        420.,
                    )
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
                                                .child(title),
                                        )
                                        .when(!subtitle.is_empty(), |s| {
                                            s.child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(t.muted)
                                                    .child(subtitle),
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
                                .min_h_0()
                                .overflow_y_scroll()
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
        let amber: gpui::Hsla = gpui::rgb(0xf59e0b).into();
        let title_text = if state.running_agents > 0 {
            format!("有 {} 个智能体运行中，确定关闭？", state.running_agents)
        } else if state.terminal_count > 0 {
            format!("有 {} 个活跃终端，确定关闭？", state.terminal_count)
        } else {
            "点击关闭按钮时执行：".to_string()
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
                        .child(label),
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
                    .w(px(316.))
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
                                            .child("记住选择"),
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
            Some(Modal::Update) => {
                self.download_and_install_update(cx);
            }
            Some(Modal::Move(_)) => {}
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
