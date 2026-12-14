use super::{Modal, SelectTarget};
use crate::{
    state::normalize_project_path,
    ui::{
        AppView,
        components::{ButtonStyle, button, field, select, text_input::TextInput, toggle_switch},
        icons::{Icon, icon},
        theme::color,
    },
};
use cm_core::{
    model::{PathMode, Project},
    presets::{CLI_PRESETS, find_preset},
};
use gpui::{AnyElement, Context, Entity, Window, div, prelude::*, px};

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
        let preview = preview
            .build_effective_startup_cmd()
            .unwrap_or_else(|| "交互式 Shell".into());
        let path = f.path.clone();
        let name = f.name.clone();
        let shells = self.shell_options(true);
        let shell_label = shells
            .iter()
            .find(|(key, _)| key == &f.project.shell)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| format!("{}（当前不可用）", f.project.shell));
        let inherited = f.project.path_mode == PathMode::Inherit;
        let current_group = f.project.group_id.clone().unwrap_or_default();
        let current_cli = if f.custom_cli {
            "__custom".to_owned()
        } else {
            f.cli.read(cx).value().trim().to_owned()
        };
        let current_shell = f.project.shell.clone();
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
                        select("project-group", group_label, t).on_click(cx.listener(
                            move |this, event: &gpui::ClickEvent, _, cx| {
                                this.show_select(
                                    SelectTarget::ProjectGroup,
                                    event.position(),
                                    groups.clone(),
                                    &current_group,
                                    cx,
                                )
                            },
                        )),
                        t,
                    )),
            )
            .child(field(
                "目录路径",
                div().flex().gap(px(7.)).child(f.path.clone()).child(
                    button("choose-project-path", "", ButtonStyle::Secondary, t)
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
                select("project-cli", cli_label, t).on_click(cx.listener(
                    move |this, event: &gpui::ClickEvent, _, cx| {
                        let mut options: Vec<_> = CLI_PRESETS
                            .iter()
                            .map(|p| (p.command.into(), p.label.into()))
                            .collect();
                        options.push(("__custom".into(), "自定义命令…".into()));
                        this.show_select(
                            SelectTarget::ProjectCli,
                            event.position(),
                            options,
                            &current_cli,
                            cx,
                        );
                    },
                )),
                t,
            ))
            .when(f.custom_cli, |s| {
                s.child(field("自定义 CLI", f.cli.clone(), t))
            })
            .child(field("附加启动参数", f.args.clone(), t))
            .child(field("自定义启动命令（优先执行）", f.command.clone(), t))
            .child(
                div()
                    .rounded(px(7.))
                    .p(px(10.))
                    .bg(t.input_bg)
                    .border_1()
                    .border_color(t.border_subtle)
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .text_size(px(11.))
                    .text_color(t.green)
                    .child(icon(Icon::Terminal, 14., t.green))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family("Cascadia Mono")
                            .child(preview),
                    ),
            )
            .child(field(
                "Shell 环境",
                select("project-shell", shell_label, t).on_click(cx.listener(
                    move |this, event: &gpui::ClickEvent, _, cx| {
                        this.show_select(
                            SelectTarget::ProjectShell,
                            event.position(),
                            shells.clone(),
                            &current_shell,
                            cx,
                        )
                    },
                )),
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
