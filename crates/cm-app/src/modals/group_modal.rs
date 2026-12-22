use super::{Modal, SelectTarget};
use crate::ui::{
    AppView,
    components::{ButtonStyle, button, field, text_input::TextInput},
    icons::{Icon, default_folder_color, icon, tinted_icon},
    theme::color,
};
use cm_core::model::Group;
use gpui::{AnyElement, Context, Entity, Window, div, prelude::*, px};

pub(crate) struct GroupForm {
    pub group: Group,
    pub editing: bool,
    pub name: Entity<TextInput>,
    pub path: Entity<TextInput>,
}

impl AppView {
    pub fn open_group(
        &mut self,
        id: Option<&str>,
        parent: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let source = id.and_then(|id| self.state.groups.iter().find(|g| g.id == id).cloned());
        let mut group = source.clone().unwrap_or_else(|| Group::new(""));
        if let Some(parent) = parent {
            group.parent_id = Some(parent.into());
        }
        if source.is_none() {
            group.sort_order = self
                .state
                .groups
                .iter()
                .map(|g| g.sort_order)
                .max()
                .unwrap_or(0)
                .saturating_add(1);
        }
        self.close_modal(window, cx);
        self.notice = None;
        let name = self.input(&group.name, "分组名称", cx);
        let path = self.input(&group.bound_path, "可选：绑定默认目录", cx);
        window.focus(&name.read(cx).focus);
        self.modal = Some(Modal::Group(Box::new(GroupForm {
            group,
            editing: source.is_some(),
            name,
            path,
        })));
        cx.notify();
    }
    pub fn render_group_form(&self, f: &GroupForm, cx: &mut Context<Self>) -> AnyElement {
        let t = self.t();
        let options = self.state.group_options(Some(&f.group.id));
        let parent = f.group.parent_id.as_deref().unwrap_or("");
        let label = options
            .iter()
            .find(|(id, _)| id == parent)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| "根级项目".into());
        let path = f.path.clone();
        let current_parent = parent.to_owned();
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(15.))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .grid()
                    .grid_cols(2)
                    .gap(px(12.))
                    .child(field("分组名称", f.name.clone(), t))
                    .child(field(
                        "父级分组",
                        self.select_trigger(
                            "group-parent",
                            SelectTarget::GroupParent,
                            label,
                            Some(
                                icon(
                                    Icon::Folder,
                                    13.5,
                                    if current_parent.is_empty() {
                                        t.muted
                                    } else {
                                        default_folder_color(t.is_dark)
                                    },
                                )
                                .into_any_element(),
                            ),
                            options,
                            current_parent,
                            cx,
                        ),
                        t,
                    )),
            )
            .child(field(
                "绑定默认目录",
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(div().flex_1().min_w_0().child(f.path.clone()))
                    .child(
                        button("choose-group-path", "", ButtonStyle::Secondary, t)
                            .child(icon(Icon::FolderSearch, 13., t.muted))
                            .child(crate::i18n::tr("选择目录"))
                            .flex_shrink_0()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.choose_directory(path.clone(), None, cx)
                            })),
                    ),
                t,
            ))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(t.muted)
                    .child(crate::i18n::tr("子项目可继承此目录；未绑定时继续查找父级分组。")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(if f.group.color.trim().is_empty() {
                        icon(Icon::Folder, 18., default_folder_color(t.is_dark))
                    } else {
                        tinted_icon(
                            Icon::Folder,
                            18.,
                            color(&f.group.color, default_folder_color(t.is_dark)),
                        )
                        .into_any_element()
                    })
                    .child(self.color_picker(&f.group.color, false, cx)),
            )
            .into_any_element()
    }
    pub fn save_group_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Group(f)) = &self.modal else {
            return;
        };
        let mut group = f.group.clone();
        let editing = f.editing;
        group.name = f.name.read(cx).value().trim().into();
        group.bound_path = f.path.read(cx).value().trim().into();
        let result = if group.name.is_empty() {
            Err("请填写分组名称".into())
        } else {
            self.state.save_group(&group, editing)
        };
        if result.is_ok() {
            self.close_modal(window, cx);
            self.message(Ok("分组已保存".into()), cx);
        }
        self.changed(result, cx);
    }
}
