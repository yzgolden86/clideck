use super::{Modal, SelectTarget};
use crate::{
    state::normalize_project_path,
    ui::{
        AppView,
        components::{ButtonStyle, button, field, icon_button, text_input::TextInput, toggle_switch},
        icons::{Icon, cli_brand_logo, cli_brand_style, default_folder_color, icon},
        theme::color,
    },
};
use cm_core::{
    model::{PathMode, Project},
    presets::{CLI_PRESETS, find_preset},
};
use gpui::{
    AnyElement, ClipboardItem, Context, Entity, FontWeight, IntoElement, Render, Window, div,
    linear_color_stop, linear_gradient, prelude::*, px, rgb,
};

#[derive(Clone)]
struct CliCardDrag {
    command: String,
    label: String,
    theme: crate::ui::theme::Theme,
}

impl Render for CliCardDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(11.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(self.theme.surface)
            .border_1()
            .border_color(self.theme.accent)
            .shadow_md()
            .flex()
            .items_center()
            .gap(px(7.))
            .child(cli_brand_logo(&self.command, 15., self.theme))
            .child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(self.theme.text)
                    .child(self.label.clone()),
            )
    }
}

fn ordered_cli_cards(order: &[String]) -> Vec<(&'static str, &'static str, &'static str)> {
    let mut all: Vec<(&'static str, &'static str, &'static str)> = CLI_PRESETS
        .iter()
        .map(|p| (p.command, p.label, preset_vendor_subtitle(p.id)))
        .collect();
    all.push(("__custom", "自定义命令", "Custom CLI"));
    if order.is_empty() {
        return all;
    }
    let mut result = Vec::with_capacity(all.len());
    for key in order {
        if let Some(pos) = all.iter().position(|(cmd, _, _)| *cmd == key.as_str()) {
            result.push(all.remove(pos));
        }
    }
    result.extend(all);
    result
}

fn reorder_cli_keys(current_keys: Vec<String>, from: &str, to: &str) -> Vec<String> {
    if from == to {
        return current_keys;
    }
    let mut keys = current_keys;
    let Some(src) = keys.iter().position(|k| k == from) else {
        return keys;
    };
    let Some(dst) = keys.iter().position(|k| k == to) else {
        return keys;
    };
    let item = keys.remove(src);
    keys.insert(dst, item);
    keys
}

pub(crate) struct ProjectForm {
    pub project: Project,
    pub editing: bool,
    pub cloning: bool,
    pub custom_cli: bool,
    pub cli_expanded: bool,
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
        let matched_preset = find_preset(&project.cli_tool);
        let custom_cli = matched_preset.is_none();
        let active_cmd = if custom_cli {
            "__custom"
        } else {
            matched_preset.map(|p| p.command).unwrap_or("")
        };
        let ordered = ordered_cli_cards(&self.state.settings.cli_preset_order);
        let cli_expanded = ordered
            .iter()
            .position(|(cmd, _, _)| *cmd == active_cmd)
            .is_some_and(|idx| idx >= 9);
        window.focus(&name.read(cx).focus);
        self.modal = Some(Modal::Project(Box::new(ProjectForm {
            project,
            editing: source.is_some() && !clone,
            cloning: clone,
            custom_cli,
            cli_expanded,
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
        let mut preview = f.project.clone();
        preview.cli_tool = f.cli.read(cx).value().into();
        preview.cli_args = f.args.read(cx).value().into();
        preview.startup_cmd = f.command.read(cx).value().into();
        let has_custom_startup = !preview.startup_cmd.trim().is_empty();
        let preview_shell = if preview.shell.is_empty() {
            if self.state.settings.default_shell.is_empty() {
                "powershell"
            } else {
                self.state.settings.default_shell.as_str()
            }
        } else {
            preview.shell.as_str()
        };
        let effective_cmd = preview.build_effective_startup_cmd_for_shell(preview_shell);
        let path = f.path.clone();
        let name = f.name.clone();
        let shells = self.shell_options(true);
        let shell_label = shells
            .iter()
            .find(|(key, _)| key == &f.project.shell)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| format!("{}（当前不可用）", f.project.shell));
        let shell_pill_label = if f.project.shell.is_empty() {
            crate::i18n::tr("默认 Shell").to_owned()
        } else {
            shell_label.clone()
        };
        let inherited = f.project.path_mode == PathMode::Inherit;
        let current_group = f.project.group_id.clone().unwrap_or_default();
        let current_cli = if f.custom_cli {
            "__custom".to_owned()
        } else {
            find_preset(f.cli.read(cx).value())
                .map(|p| p.command.to_owned())
                .unwrap_or_else(|| f.cli.read(cx).value().trim().to_owned())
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
        let cli_cards = ordered_cli_cards(&self.state.settings.cli_preset_order);
        let all_cli_keys: Vec<String> = cli_cards
            .iter()
            .map(|(cmd, _, _)| (*cmd).to_owned())
            .collect();
        let hidden_more_count = cli_cards.len().saturating_sub(9);
        let visible_cards = if f.cli_expanded {
            cli_cards.as_slice()
        } else {
            &cli_cards[..cli_cards.len().min(9)]
        };
        let teal: gpui::Hsla = rgb(0x14b8a6).into();
        let arg_color: gpui::Hsla = if t.is_dark {
            rgb(0x94a3b8).into()
        } else {
            rgb(0x475569).into()
        };
        let (preview_head, preview_rest) = match effective_cmd.as_deref() {
            Some(cmd) => {
                let trimmed = cmd.trim();
                match trimmed.split_once(char::is_whitespace) {
                    Some((h, r)) => (h.to_owned(), r.trim_start().to_owned()),
                    None => (trimmed.to_owned(), String::new()),
                }
            }
            None => ("交互式 Shell".to_owned(), String::new()),
        };
        let copy_cmd_text = effective_cmd
            .clone()
            .unwrap_or_else(|| {
                if current_shell.is_empty() {
                    "pwsh".to_owned()
                } else {
                    current_shell.clone()
                }
            });
        let prompt_glyph = if current_shell.eq_ignore_ascii_case("cmd") {
            ">"
        } else {
            "$"
        };
        let folder_tint = default_folder_color(t.is_dark);
        let shell_tint = cli_brand_style("", t.is_dark).accent;
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(13.))
            .child(
                div()
                    .w_full()
                    .min_w_0()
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
                                        folder_tint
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
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(div().flex_1().min_w_0().child(f.path.clone()))
                    .child(
                        button("choose-project-path", "", ButtonStyle::Secondary, t)
                            .gap(px(6.))
                            .child(icon(Icon::FolderSearch, 13., t.muted))
                            .child(crate::i18n::tr("选择目录"))
                            .flex_shrink_0()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.choose_directory(path.clone(), Some(name.clone()), cx)
                            })),
                    ),
                t,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        toggle_switch("path-mode", "继承分组路径", inherited, t).on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Some(Modal::Project(f)) = &mut this.modal {
                                    f.project.path_mode =
                                        if f.project.path_mode == PathMode::Inherit {
                                            PathMode::Custom
                                        } else {
                                            PathMode::Inherit
                                        };
                                }
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(t.muted)
                            .child(crate::i18n::tr(
                                "开启后自动使用所属分组绑定的默认目录，修改分组目录时子项目同步生效",
                            )),
                    ),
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
            // Linked Folders section (works during both New Project & Edit Project!)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .p(px(11.))
                    .rounded(px(10.))
                    .bg(t.input_bg.opacity(0.6))
                    .border_1()
                    .border_color(t.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(icon(Icon::Link, 12.5, t.accent))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text)
                                            .child(crate::i18n::tr("关联文件夹")),
                                    )
                                    .when(!f.project.linked_dirs.is_empty(), |row| {
                                        row.child(
                                            div()
                                                .px(px(5.5))
                                                .py(px(0.5))
                                                .rounded_full()
                                                .bg(t.accent.opacity(0.14))
                                                .text_size(px(10.))
                                                .font_family("Cascadia Mono")
                                                .text_color(t.accent)
                                                .child(f.project.linked_dirs.len().to_string()),
                                        )
                                    }),
                            )
                            .child(
                                button("project-add-linked-dir", "", ButtonStyle::Secondary, t)
                                    .h(px(25.))
                                    .px(px(9.))
                                    .rounded(px(6.))
                                    .gap(px(4.))
                                    .text_size(px(11.))
                                    .child(icon(Icon::Plus, 11.5, t.accent))
                                    .child(crate::i18n::tr("添加文件夹"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pick_linked_dir(None, cx);
                                    })),
                            ),
                    )
                    .when(f.project.linked_dirs.is_empty(), |box_div| {
                        box_div.child(
                            div()
                                .text_size(px(11.))
                                .text_color(t.muted)
                                .child(crate::i18n::tr("还没有关联任何文件夹。")),
                        )
                    })
                    .when(!f.project.linked_dirs.is_empty(), |box_div| {
                        box_div
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.))
                                    .children(f.project.linked_dirs.iter().enumerate().map(
                                        |(idx, dir)| {
                                            let leaf = std::path::Path::new(dir)
                                                .file_name()
                                                .and_then(|n| n.to_str())
                                                .unwrap_or(dir)
                                                .to_owned();
                                            let full = dir.clone();
                                            div()
                                                .id(("project-linked-row", idx))
                                                .w_full()
                                                .min_w_0()
                                                .h(px(32.))
                                                .px(px(8.))
                                                .rounded(px(7.))
                                                .bg(t.surface)
                                                .border_1()
                                                .border_color(t.border_subtle)
                                                .flex()
                                                .items_center()
                                                .gap(px(7.))
                                                .child(icon(Icon::Folder, 12.5, t.accent))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .whitespace_nowrap()
                                                        .text_size(px(11.5))
                                                        .text_color(t.text)
                                                        .child(format!("{leaf}  ·  {full}")),
                                                )
                                                .child(
                                                    icon_button(
                                                        format!("project-linked-edit-{idx}"),
                                                        Icon::Edit,
                                                        "更换文件夹",
                                                        t,
                                                    )
                                                    .w(px(21.))
                                                    .h(px(21.))
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.pick_linked_dir(Some(idx), cx);
                                                        },
                                                    )),
                                                )
                                                .child(
                                                    icon_button(
                                                        format!("project-linked-del-{idx}"),
                                                        Icon::X,
                                                        "移除",
                                                        t,
                                                    )
                                                    .w(px(21.))
                                                    .h(px(21.))
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            if let Some(Modal::Project(form)) =
                                                                &mut this.modal
                                                                && idx
                                                                    < form.project.linked_dirs.len()
                                                            {
                                                                form.project
                                                                    .linked_dirs
                                                                    .remove(idx);
                                                                cx.notify();
                                                            }
                                                        },
                                                    )),
                                                )
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .child(
                                        toggle_switch(
                                            "project-mount-linked-dirs",
                                            "同时挂载为项目子目录（.clideck-links）",
                                            f.project.mount_linked_dirs,
                                            t,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(Modal::Project(form)) = &mut this.modal {
                                                form.project.mount_linked_dirs =
                                                    !form.project.mount_linked_dirs;
                                            }
                                            cx.notify();
                                        })),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .text_size(px(10.5))
                                            .text_color(t.muted)
                                            .child(crate::i18n::tr(
                                                "关闭时默认零入侵（自动附加 --add-dir 参数并在右侧文件抽屉浏览）；开启后免拷贝映射进 .clideck-links，兼容不支持 --add-dir 的工具",
                                            )),
                                    ),
                            )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(t.muted)
                                            .child(crate::i18n::tr("CLI 智能体类型")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .text_color(t.muted.opacity(0.7))
                                            .child(crate::i18n::tr("（可拖动卡片排序）")),
                                    ),
                            )
                            .when(hidden_more_count > 0, |row| {
                                let expanded = f.cli_expanded;
                                row.child(
                                    div()
                                        .id("toggle-more-cli-cards")
                                        .h(px(21.))
                                        .px(px(7.))
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .gap(px(3.))
                                        .text_size(px(10.))
                                        .text_color(t.muted)
                                        .hover(|s| s.bg(t.surface_hover).text_color(t.text))
                                        .child(if expanded {
                                            crate::i18n::tr("收起更多").to_owned()
                                        } else {
                                            match crate::i18n::current_locale() {
                                                crate::i18n::Locale::En => format!("More (+{hidden_more_count})"),
                                                crate::i18n::Locale::ZhTw => format!("更多工具 (+{hidden_more_count})"),
                                                crate::i18n::Locale::Ja => format!("その他 (+{hidden_more_count})"),
                                                crate::i18n::Locale::ZhCn => format!("更多工具 (+{hidden_more_count})"),
                                            }
                                        })
                                        .child(icon(
                                            if expanded {
                                                Icon::ChevronUp
                                            } else {
                                                Icon::ChevronDown
                                            },
                                            10.5,
                                            t.muted,
                                        ))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(Modal::Project(form)) = &mut this.modal {
                                                form.cli_expanded = !form.cli_expanded;
                                            }
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .grid()
                            .grid_cols(3)
                            .gap(px(7.))
                            .children(visible_cards.iter().enumerate().map(
                                |(idx, &(cmd, label, subtitle))| {
                                    let active = current_cli == cmd;
                                    let brand = cli_brand_style(cmd, t.is_dark);
                                    let card_glow =
                                        brand.accent.opacity(if t.is_dark { 0.16 } else { 0.11 });
                                    let drag_payload = CliCardDrag {
                                        command: cmd.to_owned(),
                                        label: label.to_owned(),
                                        theme: t,
                                    };
                                    let keys_for_drop = all_cli_keys.clone();
                                    div()
                                        .id(("project-cli-card", idx))
                                        .relative()
                                        .h(px(46.))
                                        .px(px(9.))
                                        .rounded(px(9.))
                                        .border_1()
                                        .border_color(if active {
                                            t.accent.opacity(0.68)
                                        } else {
                                            t.border_subtle
                                        })
                                        .when(active, |s| {
                                            s.bg(linear_gradient(
                                                135.,
                                                linear_color_stop(card_glow, 0.),
                                                linear_color_stop(t.surface, 0.82),
                                            ))
                                        })
                                        .when(!active, |s| {
                                            s.bg(t.input_bg.opacity(0.76))
                                                .hover(|h| {
                                                    h.bg(t.surface_hover)
                                                        .border_color(t.border_strong)
                                                })
                                        })
                                        .cursor_pointer()
                                        .on_drag(drag_payload, |drag, _, _, cx| {
                                            cx.new(|_| drag.clone())
                                        })
                                        .drag_over::<CliCardDrag>(move |s, _, _, _| {
                                            s.border_color(t.accent).bg(t.accent.opacity(0.14))
                                        })
                                        .on_drop(cx.listener(
                                            move |this, drag: &CliCardDrag, _, cx| {
                                                let next = reorder_cli_keys(
                                                    keys_for_drop.clone(),
                                                    &drag.command,
                                                    cmd,
                                                );
                                                if next != this.state.settings.cli_preset_order {
                                                    this.state.settings.cli_preset_order = next;
                                                    let _ = this.state.settings.save(
                                                        this.state.paths.settings_path(),
                                                    );
                                                    cx.notify();
                                                }
                                            },
                                        ))
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(
                                            div()
                                                .w(px(26.))
                                                .h(px(26.))
                                                .flex_shrink_0()
                                                .rounded(px(7.))
                                                .bg(t.surface.opacity(if active { 0.92 } else { 0.65 }))
                                                .border_1()
                                                .border_color(if active {
                                                    brand.accent.opacity(0.32)
                                                } else {
                                                    t.border_subtle
                                                })
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(cli_brand_logo(cmd, 16.5, t)),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap(px(1.))
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .whitespace_nowrap()
                                                        .text_size(px(11.5))
                                                        .font_weight(if active {
                                                            FontWeight::SEMIBOLD
                                                        } else {
                                                            FontWeight::MEDIUM
                                                        })
                                                        .text_color(if active {
                                                            t.text
                                                        } else {
                                                            t.text_secondary
                                                        })
                                                        .child(crate::i18n::tr(label)),
                                                )
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .whitespace_nowrap()
                                                        .text_size(px(9.5))
                                                        .text_color(t.muted)
                                                        .child(crate::i18n::tr(subtitle)),
                                                ),
                                        )
                                        .when(active, |s| {
                                            s.child(
                                                div()
                                                    .absolute()
                                                    .top(px(5.))
                                                    .right(px(5.))
                                                    .w(px(14.))
                                                    .h(px(14.))
                                                    .rounded_full()
                                                    .bg(t.accent)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(icon(Icon::Check, 9., t.accent_fg)),
                                            )
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if let Some(Modal::Project(form)) = &mut this.modal {
                                                if cmd == "__custom" {
                                                    form.custom_cli = true;
                                                    let focus = form.cli.read(cx).focus.clone();
                                                    window.focus(&focus);
                                                } else {
                                                    form.custom_cli = false;
                                                    form.cli.update(cx, |input, cx| input.set(cmd, cx));
                                                }
                                            }
                                            cx.notify();
                                        }))
                                },
                            )),
                    ),
            )
            .when(f.custom_cli, |s| {
                s.child(field("自定义 CLI", f.cli.clone(), t))
            })
            .child(field("附加启动参数", f.args.clone(), t))
            .child(field("自定义启动命令（优先执行）", f.command.clone(), t))
            .child({
                let glow_start = preview_style
                    .accent
                    .opacity(if t.is_dark { 0.16 } else { 0.11 });
                let glow_border = preview_style
                    .accent
                    .opacity(if t.is_dark { 0.30 } else { 0.28 });
                div()
                    .relative()
                    .h(px(40.))
                    .rounded(px(9.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(glow_border)
                    .bg(linear_gradient(
                        115.,
                        linear_color_stop(glow_start, 0.),
                        linear_color_stop(t.input_bg, 0.72),
                    ))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .w(px(3.))
                            .h_full()
                            .flex_shrink_0()
                            .bg(linear_gradient(
                                180.,
                                linear_color_stop(preview_style.accent, 0.),
                                linear_color_stop(preview_style.accent.opacity(0.45), 1.),
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pl(px(10.))
                            .pr(px(6.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(cli_brand_logo(preview_brand_key, 17., t))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .font_family("Cascadia Mono")
                                    .text_size(px(12.))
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
                                            .text_color(t.text)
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
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .px(px(6.5))
                                            .py(px(1.5))
                                            .rounded(px(5.))
                                            .bg(t.surface.opacity(0.85))
                                            .border_1()
                                            .border_color(t.border_subtle)
                                            .text_size(px(10.))
                                            .text_color(t.text_secondary)
                                            .child(shell_pill_label),
                                    )
                                    .when(f.project.use_herdr, |s| {
                                        s.child(
                                            div()
                                                .px(px(6.5))
                                                .py(px(1.5))
                                                .rounded(px(5.))
                                                .bg(teal.opacity(0.14))
                                                .border_1()
                                                .border_color(teal.opacity(0.32))
                                                .text_size(px(10.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(teal)
                                                .child("Herdr"),
                                        )
                                    })
                                    .child(
                                        icon_button(
                                            "copy-preview-cmd",
                                            Icon::Copy,
                                            "复制启动命令",
                                            t,
                                        )
                                        .w(px(24.))
                                        .h(px(24.))
                                        .rounded(px(6.))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                copy_cmd_text.clone(),
                                            ));
                                            this.message(Ok("已复制启动命令".into()), cx);
                                        })),
                                    ),
                            ),
                    )
            })
            .child(field(
                "Shell 环境",
                self.select_trigger(
                    "project-shell",
                    SelectTarget::ProjectShell,
                    shell_label,
                    Some(icon(Icon::Terminal, 13.5, shell_tint).into_any_element()),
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
                                        .child(crate::i18n::tr("启动时按需拉起 herdr-core，关闭标签仅断开视图，后台智能体持续运行")),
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
            .child(div().text_size(px(11.)).text_color(t.muted).child(crate::i18n::tr("配色")))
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
        project.updated_at = cm_core::model::now_timestamp();
        let result = normalize_project_path(&mut project, &self.state.groups)
            .and_then(|()| {
                let eff_path = cm_core::model::resolve_effective_path(&project, &self.state.groups);
                let mut shared_configs: Vec<_> = self
                    .state
                    .projects
                    .iter()
                    .filter(|candidate| !editing || candidate.id != project.id)
                    .map(|candidate| {
                        (
                            std::path::PathBuf::from(cm_core::model::resolve_effective_path(
                                candidate,
                                &self.state.groups,
                            )),
                            candidate.linked_dirs.clone(),
                            candidate.mount_linked_dirs,
                        )
                    })
                    .collect();
                shared_configs.push((
                    std::path::PathBuf::from(&eff_path),
                    project.linked_dirs.clone(),
                    project.mount_linked_dirs,
                ));
                cm_core::linked_dirs::sync_linked_junctions_for_shared_dir(
                    std::path::Path::new(&eff_path),
                    &shared_configs,
                )
                .map_err(|e| e.to_string())?;
                self.state.save_project(&project, editing)
            });
        if result.is_ok() {
            if self.workspace.right_drawer == Some(crate::workspace::RightDrawerTab::Files) {
                self.sync_file_explorer_root(cx);
            }
            self.close_modal(window, cx);
            self.message(Ok("项目已保存".into()), cx);
        }
        self.changed(result, cx);
    }
}

fn preset_vendor_subtitle(id: &str) -> &'static str {
    match id {
        "" => "本地交互终端",
        "claude" => "Anthropic",
        "codex" => "OpenAI",
        "agy" => "Google",
        "codebuddy" => "Tencent",
        "hermes" => "Nous Agent",
        "opencode" => "Open Source",
        "kimi" => "Moonshot",
        "qwen" => "Alibaba",
        "pi" => "Pi Coding",
        "copilot" => "GitHub",
        "grok" => "xAI",
        "dsh-tui" => "DeepSeek",
        _ => "Custom CLI",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_cards_respect_saved_order_and_append_new_presets() {
        let custom = vec!["agy".to_owned(), "codebuddy".to_owned(), "unknown-cli".to_owned()];
        let cards = ordered_cli_cards(&custom);
        assert_eq!(cards[0].0, "agy");
        assert_eq!(cards[1].0, "codebuddy");
        // All presets + custom card must still be preserved without duplicates
        assert_eq!(cards.len(), CLI_PRESETS.len() + 1);
        assert!(cards.iter().any(|(cmd, _, _)| *cmd == "__custom"));
    }

    #[test]
    fn reorder_cli_keys_moves_source_before_target() {
        let keys = vec![
            "".to_owned(),
            "claude".to_owned(),
            "codex".to_owned(),
            "agy".to_owned(),
        ];
        let moved = reorder_cli_keys(keys, "agy", "claude");
        assert_eq!(moved, vec!["", "agy", "claude", "codex"]);
    }
}
