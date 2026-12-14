use super::{Modal, SelectTarget};
use crate::{
    state::normalize_project_path,
    ui::{
        AppView,
        components::{ButtonStyle, button, field, text_input::TextInput, toggle_switch},
        icons::{Icon, cli_brand_badge, cli_brand_style, icon},
        theme::color,
    },
};
use cm_core::{
    model::{PathMode, Project},
    presets::{CLI_PRESETS, find_preset},
};
use gpui::{
    AnyElement, BoxShadow, Context, Entity, FontWeight, Window, div, hsla, linear_color_stop,
    linear_gradient, point, prelude::*, px, rgb,
};

pub(crate) struct ProjectForm {
    pub project: Project,
    pub editing: bool,
    pub cloning: bool,
    pub custom_cli: bool,
    pub name: Entity<TextInput>,
    pub path: Entity<TextInput>,
    pub cli: Entity<TextInput>,
    pub args: Entity<TextInput>,
    pub command: Entity<TextInput>,
    pub env: Entity<TextInput>,
}

impl AppView {
    pub fn open_project(
        &mut self,
        id: Option<&str>,
        group: Option<&str>,
        clone: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let source = id.and_then(|id| self.state.project(id).cloned());
        let mut project = source.clone().unwrap_or_else(|| Project::new("", ""));
        if clone {
            let fresh = Project::new(format!("{} (copy)", project.name), project.path.clone());
            project.id = fresh.id;
            project.name = fresh.name;
            project.created_at = fresh.created_at;
            project.updated_at = fresh.updated_at;
        }
        if let Some(group) = group {
            project.group_id = Some(group.into());
        }
        if source.is_none() || clone {
            project.sort_order = self
                .state
                .projects
                .iter()
                .map(|p| p.sort_order)
                .chain(self.state.groups.iter().map(|g| g.sort_order))
                .max()
                .unwrap_or(0)
                .saturating_add(1);
        }
        self.close_modal(window, cx);
        self.notice = None;
        let name = self.input(&project.name, "留空时使用目录名", cx);
        let path = self.input(&project.path, "C:\\Projects\\my-project", cx);
        let cli = self.input(&project.cli_tool, "自定义命令或可执行路径", cx);
        let args = self.input(&project.cli_args, "例如 --resume", cx);
        let command = self.input(&project.startup_cmd, "可选：覆盖 CLI 与附加参数", cx);
        let t = self.t();
        let env = cx.new(|cx| {
            TextInput::new_multiline(&project.env_vars, "每行 KEY=VALUE，或粘贴 JSON 对象", t, cx)
        });
        self.form_subscriptions
            .push(cx.observe(&env, |_, _, cx| cx.notify()));
        let custom_cli = find_preset(&project.cli_tool).is_none();
        window.focus(&name.read(cx).focus);
        self.modal = Some(Modal::Project(Box::new(ProjectForm {
            project,
            editing: source.is_some() && !clone,
            cloning: clone,
            custom_cli,
            name,
            path,
            cli,
            args,
            command,
            env,
        })));
        cx.notify();
    }
    pub fn render_project_form(&self, f: &ProjectForm, cx: &mut Context<Self>) -> AnyElement {
        let t = self.t();
        let groups = self.state.group_options(None);
        let group_label = groups
            .iter()
            .find(|(id, _)| Some(id.as_str()) == f.project.group_id.as_deref().or(Some("")))
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| "根级项目".into());
        let cli_label = if f.custom_cli {
            "自定义命令"
        } else {
            find_preset(f.cli.read(cx).value())
                .map(|p| p.label)
                .unwrap_or("自定义命令")
        };
        let mut preview = f.project.clone();
        preview.cli_tool = f.cli.read(cx).value().into();
        preview.cli_args = f.args.read(cx).value().into();
        preview.startup_cmd = f.command.read(cx).value().into();
        let has_custom_startup = !preview.startup_cmd.trim().is_empty();
        let effective_cmd = preview.build_effective_startup_cmd();
        let path = f.path.clone();
        let name = f.name.clone();
        let shells = self.shell_options(true);
        let shell_label = shells
            .iter()
            .find(|(key, _)| key == &f.project.shell)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| format!("{}（当前不可用）", f.project.shell));
        let shell_pill_label = if f.project.shell.is_empty() {
            "默认 Shell".to_owned()
        } else {
            shell_label.clone()
        };
        let inherited = f.project.path_mode == PathMode::Inherit;
        let current_group = f.project.group_id.clone().unwrap_or_default();
        let current_cli = if f.custom_cli {
            "__custom".to_owned()
        } else {
            f.cli.read(cx).value().trim().to_owned()
        };
        let cli_for_preview = f.cli.read(cx).value().trim().to_owned();
        let preview_brand_key = if has_custom_startup {
            effective_cmd
                .as_deref()
                .and_then(|c| c.split_whitespace().next())
                .filter(|first| find_preset(first).is_some())
                .unwrap_or(cli_for_preview.as_str())
        } else {
            cli_for_preview.as_str()
        };
        let preview_style = cli_brand_style(preview_brand_key, t.is_dark);
        let current_shell = f.project.shell.clone();
        let mut cli_options: Vec<_> = CLI_PRESETS
            .iter()
            .map(|p| (p.command.into(), p.label.into()))
            .collect();
        cli_options.push(("__custom".into(), "自定义命令…".into()));
        let amber: gpui::Hsla = rgb(0xf59e0b).into();
        let teal: gpui::Hsla = rgb(0x14b8a6).into();
        let arg_color: gpui::Hsla = if t.is_dark {
            rgb(0x7dd3fc).into()
        } else {
            rgb(0x0369a1).into()
        };
        let (preview_caption, preview_head, preview_rest) = match effective_cmd.as_deref() {
            Some(cmd) => {
                let trimmed = cmd.trim();
                let (head, rest) = match trimmed.split_once(char::is_whitespace) {
                    Some((h, r)) => (h.to_owned(), r.trim_start().to_owned()),
                    None => (trimmed.to_owned(), String::new()),
                };
                (
                    if has_custom_startup {
                        "自定义启动命令"
                    } else {
                        "启动命令预览"
                    },
                    head,
                    rest,
                )
            }
            None => ("默认交互终端", "交互式 Shell".to_owned(), String::new()),
        };
        let prompt_glyph = if current_shell.eq_ignore_ascii_case("cmd") {
            ">"
        } else {
            "$"
        };
        let is_obsidian_brand = matches!(
            preview_style.icon,
            Icon::CliCodex | Icon::CliGrok | Icon::CliOpencode
        );
        let stripe_top = if is_obsidian_brand {
            preview_style.accent
        } else {
            preview_style.top
        };
        let stripe_bottom = if is_obsidian_brand {
            preview_style.accent.opacity(0.45)
        } else {
            preview_style.bottom
        };
        let card_glow = if is_obsidian_brand {
            preview_style.accent.opacity(if t.is_dark { 0.11 } else { 0.06 })
        } else {
            preview_style.top.opacity(if t.is_dark { 0.17 } else { 0.09 })
        };
        let card_border = if is_obsidian_brand {
            preview_style.accent.opacity(if t.is_dark { 0.26 } else { 0.22 })
        } else if t.is_dark {
            preview_style.accent.opacity(0.32)
        } else {
            preview_style.top.opacity(0.34)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(13.))
            .child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(12.))
                    .child(field("项目名称", f.name.clone(), t))
                    .child(field(
                        "所属分组",
                        self.select_trigger(
                            "project-group",
                            SelectTarget::ProjectGroup,
                            group_label,
                            Some(
                                icon(
                                    Icon::Folder,
                                    13.5,
                                    if current_group.is_empty() {
                                        t.muted
                                    } else {
                                        amber.opacity(0.88)
                                    },
                                )
                                .into_any_element(),
                            ),
                            groups,
                            current_group,
                            cx,
                        ),
                        t,
                    )),
            )
            .child(field(
                "目录路径",
                div().flex().gap(px(7.)).child(f.path.clone()).child(
                    button("choose-project-path", "", ButtonStyle::Secondary, t)
                        .gap(px(6.))
                        .child(icon(Icon::FolderSearch, 13., t.muted))
                        .child("选择目录")
                        .flex_shrink_0()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choose_directory(path.clone(), Some(name.clone()), cx)
                        })),
                ),
                t,
            ))
            .child(
                toggle_switch("path-mode", "继承分组路径", inherited, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        if let Some(Modal::Project(f)) = &mut this.modal {
                            f.project.path_mode = if f.project.path_mode == PathMode::Inherit {
                                PathMode::Custom
                            } else {
                                PathMode::Inherit
                            };
                        }
                        cx.notify();
                    },
                )),
            )
            .when(inherited, |s| {
                let path = cm_core::model::resolve_effective_path(&f.project, &self.state.groups);
                s.child(div().text_size(px(11.)).text_color(t.muted).child(format!(
                    "有效目录：{}",
                    if path.is_empty() {
                        "未绑定目录"
                    } else {
                        &path
                    }
                )))
            })
            .child(field(
                "CLI 智能体类型",
                self.select_trigger(
                    "project-cli",
                    SelectTarget::ProjectCli,
                    cli_label,
                    Some(cli_brand_badge(&current_cli, 19., t).into_any_element()),
                    cli_options,
                    current_cli,
                    cx,
                ),
                t,
            ))
            .when(f.custom_cli, |s| {
                s.child(field("自定义 CLI", f.cli.clone(), t))
            })
            .child(field("附加启动参数", f.args.clone(), t))
            .child(field("自定义启动命令（优先执行）", f.command.clone(), t))
            .child(
                div()
                    .relative()
                    .rounded(px(10.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(card_border)
                    .bg(linear_gradient(
                        135.,
                        linear_color_stop(card_glow, 0.),
                        linear_color_stop(t.input_bg, 0.76),
                    ))
                    .shadow(vec![BoxShadow {
                        color: hsla(0., 0., 0., if t.is_dark { 0.24 } else { 0.07 }),
                        offset: point(px(0.), px(2.)),
                        blur_radius: px(8.),
                        spread_radius: px(0.),
                    }])
                    .flex()
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .w(px(3.5))
                            .bg(linear_gradient(
                                180.,
                                linear_color_stop(stripe_top, 0.),
                                linear_color_stop(stripe_bottom, 1.),
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pl(px(15.5))
                            .pr(px(12.))
                            .py(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(11.))
                            .child(cli_brand_badge(preview_brand_key, 30., t))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(t.muted)
                                                    .child(preview_caption),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.))
                                                    .flex_shrink_0()
                                                    .child(
                                                        div()
                                                            .px(px(7.))
                                                            .py(px(1.5))
                                                            .rounded_full()
                                                            .bg(t.surface)
                                                            .border_1()
                                                            .border_color(t.border_subtle)
                                                            .text_size(px(10.))
                                                            .text_color(t.text_secondary)
                                                            .child(shell_pill_label),
                                                    )
                                                    .when(f.project.use_herdr, |s| {
                                                        s.child(
                                                            div()
                                                                .px(px(7.))
                                                                .py(px(1.5))
                                                                .rounded_full()
                                                                .bg(teal.opacity(0.16))
                                                                .border_1()
                                                                .border_color(teal.opacity(0.38))
                                                                .text_size(px(10.))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(teal)
                                                                .child("Herdr 编排"),
                                                        )
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .font_family("Cascadia Mono")
                                            .text_size(px(12.5))
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .text_color(preview_style.accent.opacity(0.72))
                                                    .child(prompt_glyph),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(preview_style.accent)
                                                    .child(preview_head),
                                            )
                                            .when(!preview_rest.is_empty(), |s| {
                                                s.child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .whitespace_nowrap()
                                                        .text_color(arg_color)
                                                        .child(preview_rest),
                                                )
                                            }),
                                    ),
                            ),
                    ),
            )
            .child(field(
                "Shell 环境",
                self.select_trigger(
                    "project-shell",
                    SelectTarget::ProjectShell,
                    shell_label,
                    Some(icon(Icon::Terminal, 13.5, t.green.opacity(0.88)).into_any_element()),
                    shells,
                    current_shell,
                    cx,
                ),
                t,
            ))
            .when(
                self.workspace.herdr_bin.is_some() || f.project.use_herdr,
                |s| {
                    let enabled = f.project.use_herdr;
                    s.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .child(
                                toggle_switch(
                                    "project-use-herdr",
                                    "使用 Herdr 编排模式（持久化 + 多智能体互通）",
                                    enabled,
                                    t,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(Modal::Project(f)) = &mut this.modal {
                                        f.project.use_herdr = !f.project.use_herdr;
                                    }
                                    cx.notify();
                                })),
                            )
                            .when(enabled, |s| {
                                s.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(t.muted)
                                        .child("启动时按需拉起 herdr-core，关闭标签仅断开视图，后台智能体持续运行"),
                                )
                            }),
                    )
                },
            )
            .child(field("环境变量（JSON / KEY=VALUE）", f.env.clone(), t))
            .child(self.color_picker(&f.project.color, true, cx))
            .into_any_element()
    }
    pub fn color_picker(&self, current: &str, project: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = self.t();
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().text_size(px(11.)).text_color(t.muted).child("配色"))
            .children(
                ["", "#D47451", "#74AA9C", "#8AB4F8", "#B5A4ED", "#D7B773"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, hex)| {
                        div()
                            .id(gpui::SharedString::from(format!("color-{i}")))
                            .w(px(24.))
                            .h(px(24.))
                            .rounded_full()
                            .border_1()
                            .border_color(if current == hex {
                                t.accent
                            } else {
                                gpui::transparent_black()
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .child(
                                div()
                                    .w(px(15.))
                                    .h(px(15.))
                                    .rounded_full()
                                    .bg(color(hex, t.muted)),
                            )
                            .tooltip(move |_, cx| {
                                cx.new(move |_| {
                                    super::ColorTip(if hex.is_empty() { "默认" } else { hex }, t)
                                })
                                .into()
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                match &mut this.modal {
                                    Some(Modal::Project(f)) if project => {
                                        f.project.color = hex.into()
                                    }
                                    Some(Modal::Group(f)) if !project => f.group.color = hex.into(),
                                    _ => {}
                                }
                                cx.notify();
                            }))
                    }),
            )
            .into_any_element()
    }
    pub fn shell_options(&self, global: bool) -> Vec<(String, String)> {
        let mut options = vec![(
            String::new(),
            if global {
                "跟随全局默认"
            } else {
                "Windows PowerShell（默认）"
            }
            .into(),
        )];
        for shell in &self.shells {
            options.push((
                shell.key.clone(),
                match shell.key.as_str() {
                    "pwsh" => "PowerShell 7",
                    "powershell" => "Windows PowerShell",
                    "cmd" => "CMD",
                    "gitbash" => "Git Bash",
                    "wsl" => "WSL",
                    other => other,
                }
                .into(),
            ));
        }
        options
    }
    pub fn save_project_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Project(f)) = &self.modal else {
            return;
        };
        let mut project = f.project.clone();
        let editing = f.editing;
        project.name = f.name.read(cx).value().into();
        project.path = f.path.read(cx).value().trim().into();
        project.cli_tool = f.cli.read(cx).value().trim().into();
        project.cli_args = f.args.read(cx).value().trim().into();
        project.startup_cmd = f.command.read(cx).value().trim().into();
        project.env_vars = f.env.read(cx).value().into();
        project.updated_at = Project::new("", "").updated_at;
        let result = normalize_project_path(&mut project, &self.state.groups)
            .and_then(|()| self.state.save_project(&project, editing));
        if result.is_ok() {
            self.close_modal(window, cx);
            self.message(Ok("项目已保存".into()), cx);
        }
        self.changed(result, cx);
    }
}
