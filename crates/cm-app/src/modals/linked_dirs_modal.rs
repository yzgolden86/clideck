use crate::{
    i18n::{Locale, current_locale, tr},
    modals::Modal,
    ui::{
        AppView,
        components::{ButtonStyle, button, icon_button, toggle_switch},
        icons::{Icon, default_folder_color, icon},
    },
};
use cm_core::linked_dirs::{
    LinkedDirError, sync_linked_junctions_for_shared_dir, validate_linked_dir,
};
use gpui::{AnyElement, Context, FontWeight, PathPromptOptions, Window, div, prelude::*, px, rgba};
use std::path::Path;

pub(crate) struct LinkedDirsState {
    pub project_id: String,
    pub primary_path: String,
    pub linked_dirs: Vec<String>,
    pub mount_linked_dirs: bool,
}

impl AppView {
    pub fn open_linked_dirs(&mut self, project_id: &str, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(project) = self.state.project(project_id).cloned() else {
            return;
        };
        let primary_path = self.state.path(&project);
        self.open_modal_with_focus(
            Modal::LinkedDirs(Box::new(LinkedDirsState {
                project_id: project.id,
                primary_path,
                linked_dirs: project.linked_dirs,
                mount_linked_dirs: project.mount_linked_dirs,
            })),
            cx,
        );
    }

    pub fn pick_linked_dir(&mut self, replace_index: Option<usize>, cx: &mut Context<Self>) {
        let prompt_text = if replace_index.is_some() {
            match current_locale() {
                Locale::En => "Select replacement folder",
                Locale::ZhTw => "選擇要替換的資料夾",
                Locale::Ja => "変更先のフォルダを選択",
                Locale::ZhCn => "选择要替换的文件夹",
            }
        } else {
            match current_locale() {
                Locale::En => "Select folder to link",
                Locale::ZhTw => "選擇要關聯的資料夾",
                Locale::Ja => "関連付けるフォルダを選択",
                Locale::ZhCn => "选择要关联的文件夹",
            }
        };
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: replace_index.is_none(),
            prompt: Some(prompt_text.into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = response.await {
                let _ = this.update(cx, |this, cx| {
                    let primary_path = match &this.modal {
                        Some(Modal::LinkedDirs(state)) => state.primary_path.clone(),
                        Some(Modal::Project(form)) => {
                            let mut probe = form.project.clone();
                            probe.path = form.path.read(cx).value().trim().to_owned();
                            cm_core::model::resolve_effective_path(&probe, &this.state.groups)
                        }
                        _ => return,
                    };
                    let linked_dirs: &mut Vec<String> = match &mut this.modal {
                        Some(Modal::LinkedDirs(state)) => &mut state.linked_dirs,
                        Some(Modal::Project(form)) => &mut form.project.linked_dirs,
                        _ => return,
                    };

                    let mut error_msg: Option<&'static str> = None;
                    let mut changed = false;

                    if let Some(idx) = replace_index {
                        if idx < linked_dirs.len()
                            && let Some(path) = paths.into_iter().next()
                        {
                            let others: Vec<String> = linked_dirs
                                .iter()
                                .enumerate()
                                .filter(|(i, _)| *i != idx)
                                .map(|(_, v)| v.clone())
                                .collect();
                            match validate_linked_dir(Path::new(&primary_path), &path, &others) {
                                Ok(normalized) => {
                                    linked_dirs[idx] = normalized;
                                    changed = true;
                                }
                                Err(err) => error_msg = Some(linked_dir_error_message(err)),
                            }
                        }
                    } else {
                        for path in paths {
                            match validate_linked_dir(
                                Path::new(&primary_path),
                                &path,
                                linked_dirs,
                            ) {
                                Ok(normalized) => {
                                    linked_dirs.push(normalized);
                                    changed = true;
                                }
                                Err(err) => error_msg = Some(linked_dir_error_message(err)),
                            }
                        }
                    }

                    if changed {
                        cx.notify();
                    }
                    if let Some(err) = error_msg {
                        this.message(Err(err.to_owned()), cx);
                    }
                });
            }
        })
        .detach();
    }

    pub fn save_linked_dirs_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::LinkedDirs(state)) = &self.modal else {
            return;
        };
        let project_id = state.project_id.clone();
        let primary_path = state.primary_path.clone();
        let linked_dirs = state.linked_dirs.clone();
        let mount_linked_dirs = state.mount_linked_dirs;

        let Some(mut project) = self.state.project(&project_id).cloned() else {
            self.close_modal(window, cx);
            return;
        };
        project.linked_dirs = linked_dirs.clone();
        project.mount_linked_dirs = mount_linked_dirs;
        project.updated_at = cm_core::model::now_timestamp();

        let shared_configs = self
            .state
            .projects
            .iter()
            .map(|candidate| {
                let effective = if candidate.id == project.id {
                    &project
                } else {
                    candidate
                };
                (
                    std::path::PathBuf::from(cm_core::model::resolve_effective_path(
                        effective,
                        &self.state.groups,
                    )),
                    effective.linked_dirs.clone(),
                    effective.mount_linked_dirs,
                )
            })
            .collect::<Vec<_>>();
        if let Err(err) =
            sync_linked_junctions_for_shared_dir(Path::new(&primary_path), &shared_configs)
        {
            self.message(Err(err.to_string()), cx);
            return;
        }

        let result = self.state.save_project(&project, true);
        if result.is_ok() {
            if self.workspace.right_drawer == Some(crate::workspace::RightDrawerTab::Files) {
                self.sync_file_explorer_root(cx);
            }
            self.close_modal(window, cx);
            self.message(Ok(tr("关联文件夹已保存").to_owned()), cx);
        }
        self.changed(result, cx);
    }

    pub(super) fn render_linked_dirs_shell(
        &self,
        state: &LinkedDirsState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.t();
        let folder_tint = default_folder_color(t.is_dark);
        let viewport_w = (f32::from(window.viewport_size().width) - 40.).max(320.);
        let panel_w = 540.0_f32.min(viewport_w);
        let max_h = (f32::from(window.viewport_size().height) - 64.).max(320.);
        let primary = if state.primary_path.is_empty() {
            tr("未绑定目录").to_owned()
        } else {
            state.primary_path.clone()
        };

        div()
            .id("linked-dirs-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(if t.is_dark { 0x00000099 } else { 0x0000004d }))
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .child(
                div()
                    .id("linked-dirs-panel")
                    .w(px(panel_w))
                    .max_h(px(max_h))
                    .rounded(px(14.))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.border_strong)
                    .shadow_lg()
                    .occlude()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                        this.close_modal(window, cx);
                    }))
                    // Header
                    .child(
                        div()
                            .px(px(22.))
                            .pt(px(20.))
                            .pb(px(14.))
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.))
                                    .child(
                                        div()
                                            .text_size(px(16.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text)
                                            .child(tr("关联的文件夹")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(t.muted)
                                            .child(tr(
                                                "把其他文件夹关联进来，智能体就能在同一工作空间跨项目读取参考资料，无需重复拷贝文件。",
                                            )),
                                    ),
                            )
                            .child(
                                icon_button("close-linked-dirs", Icon::X, "关闭", t).on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.close_modal(window, cx)
                                    }),
                                ),
                            ),
                    )
                    // Body
                    .child(
                        div()
                            .id("linked-dirs-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px(px(22.))
                            .pb(px(16.))
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            // Primary workspace folder pill
                            .child(
                                div()
                                    .h(px(40.))
                                    .px(px(12.))
                                    .rounded(px(9.))
                                    .bg(t.input_bg)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(icon(Icon::Folder, 14., folder_tint))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .font_family("Cascadia Mono")
                                            .text_size(px(12.))
                                            .text_color(t.text)
                                            .child(primary),
                                    )
                                    .child(
                                        div()
                                            .px(px(6.))
                                            .py(px(1.5))
                                            .rounded(px(5.))
                                            .bg(t.accent.opacity(0.14))
                                            .text_size(px(10.))
                                            .text_color(t.accent)
                                            .child(tr("主目录")),
                                    ),
                            )
                            // Linked folders list container
                            .child(
                                div()
                                    .w_full()
                                    .min_h(px(84.))
                                    .p(px(10.))
                                    .rounded(px(10.))
                                    .bg(t.pane.opacity(0.7))
                                    .border_1()
                                    .border_color(t.border_subtle)
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .when(state.linked_dirs.is_empty(), |box_div| {
                                        box_div
                                            .items_center()
                                            .justify_center()
                                            .py(px(22.))
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .text_color(t.muted)
                                                    .child(tr("还没有关联任何文件夹。")),
                                            )
                                    })
                                    .children(state.linked_dirs.iter().enumerate().map(
                                        |(idx, dir)| {
                                            let leaf = Path::new(dir)
                                                .file_name()
                                                .and_then(|n| n.to_str())
                                                .unwrap_or(dir)
                                                .to_owned();
                                            let full = dir.clone();
                                            let exists = Path::new(dir).is_dir();
                                            div()
                                                .id(("linked-dir-row", idx))
                                                .h(px(36.))
                                                .px(px(10.))
                                                .rounded(px(8.))
                                                .bg(t.surface)
                                                .border_1()
                                                .border_color(t.border_subtle)
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .child(icon(
                                                    Icon::Link,
                                                    13.,
                                                    if exists { t.accent } else { t.danger },
                                                ))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .flex()
                                                        .flex_col()
                                                        .child(
                                                            div()
                                                                .min_w_0()
                                                                .overflow_hidden()
                                                                .whitespace_nowrap()
                                                                .text_size(px(12.))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(t.text)
                                                                .child(leaf),
                                                        )
                                                        .child(
                                                            div()
                                                                .min_w_0()
                                                                .overflow_hidden()
                                                                .whitespace_nowrap()
                                                                .font_family("Cascadia Mono")
                                                                .text_size(px(10.))
                                                                .text_color(t.muted)
                                                                .child(full),
                                                        ),
                                                )
                                                .child(
                                                    icon_button(
                                                        format!("edit-linked-dir-{idx}"),
                                                        Icon::Edit,
                                                        "更换文件夹",
                                                        t,
                                                    )
                                                    .w(px(22.))
                                                    .h(px(22.))
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.pick_linked_dir(Some(idx), cx);
                                                        },
                                                    )),
                                                )
                                                .child(
                                                    icon_button(
                                                        format!("remove-linked-dir-{idx}"),
                                                        Icon::X,
                                                        "移除",
                                                        t,
                                                    )
                                                    .w(px(22.))
                                                    .h(px(22.))
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            if let Some(Modal::LinkedDirs(st)) =
                                                                &mut this.modal
                                                                && idx < st.linked_dirs.len()
                                                            {
                                                                st.linked_dirs.remove(idx);
                                                                cx.notify();
                                                            }
                                                        },
                                                    )),
                                                )
                                        },
                                    )),
                            )
                            // Add folder button row
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        button("add-linked-dir", "", ButtonStyle::Secondary, t)
                                            .h(px(32.))
                                            .px(px(12.))
                                            .rounded(px(999.))
                                            .gap(px(6.))
                                            .child(icon(Icon::Plus, 13., t.accent))
                                            .child(tr("添加文件夹"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.pick_linked_dir(None, cx);
                                            })),
                                    ),
                            )
                            // Optional NTFS Junction mount toggle (Mode A default off)
                            .child(
                                div()
                                    .mt(px(4.))
                                    .p(px(12.))
                                    .rounded(px(10.))
                                    .bg(t.input_bg.opacity(0.65))
                                    .border_1()
                                    .border_color(t.border_subtle)
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(
                                        toggle_switch(
                                            "toggle-mount-linked-dirs",
                                            "同时挂载为项目子目录（.clideck-links）",
                                            state.mount_linked_dirs,
                                            t,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(Modal::LinkedDirs(st)) = &mut this.modal {
                                                st.mount_linked_dirs = !st.mount_linked_dirs;
                                                cx.notify();
                                            }
                                        })),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(t.muted)
                                            .child(tr(
                                                "默认通过 --add-dir 参数与文件抽屉零入侵关联；开启后将用 NTFS 目录联接点免拷贝映射并自动写入 .git/info/exclude，兼容任意 CLI 工具。",
                                            )),
                                    ),
                            ),
                    )
                    // Footer
                    .child(
                        div()
                            .px(px(22.))
                            .py(px(14.))
                            .bg(t.pane_header)
                            .border_t_1()
                            .border_color(t.border_subtle)
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                button("cancel-linked-dirs", "取消", ButtonStyle::Secondary, t)
                                    .h(px(32.))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close_modal(window, cx);
                                    })),
                            )
                            .child(
                                button("save-linked-dirs", "完成", ButtonStyle::Primary, t)
                                    .h(px(32.))
                                    .px(px(16.))
                                    .rounded(px(999.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save_linked_dirs_modal(window, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}

fn linked_dir_error_message(err: LinkedDirError) -> &'static str {
    match err {
        LinkedDirError::SameAsPrimary => tr("不能关联项目自身主目录"),
        LinkedDirError::AncestorOrDescendant => tr("不能关联主目录的父级或子级目录（防止递归循环）"),
        LinkedDirError::Duplicate => tr("该文件夹已在关联列表中"),
        LinkedDirError::NotFound => tr("所选路径不是有效文件夹"),
    }
}
