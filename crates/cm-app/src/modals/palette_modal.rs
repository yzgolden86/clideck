use crate::ui::{
    AppView,
    components::{ButtonStyle, button, kbd},
    icons::{Icon, cli_brand_logo, cli_brand_style, default_folder_color, icon},
};
use cm_core::presets::find_preset;
use gpui::{AnyElement, Context, FontWeight, Hsla, Window, div, prelude::*, px, rgba};

#[derive(Clone)]
pub(crate) struct PaletteEntry {
    pub id: String,
    pub title: String,
    pub group: String,
    pub detail: String,
    pub cli_tool: Option<String>,
    pub mark: Icon,
    pub accent: Hsla,
}

impl AppView {
    pub fn palette_entries(&self, cx: &Context<Self>) -> Vec<PaletteEntry> {
        let query = self.palette_search.read(cx).value().trim().to_lowercase();
        let groups = self.state.group_options(None);
        let mut entries = Vec::new();
        let t = self.t();
        for project in &self.state.projects {
            let group = project
                .group_id
                .as_ref()
                .and_then(|id| groups.iter().find(|(key, _)| key == id))
                .map(|(_, name)| name.as_str())
                .unwrap_or("根级项目");
            let preset = find_preset(&project.cli_tool);
            let detail = preset.map(|p| p.label).unwrap_or("自定义命令");
            let searchable = format!(
                "{} {} {} {} {}",
                project.name,
                group,
                detail,
                project.cli_tool,
                self.state.path(project)
            )
            .to_lowercase();
            if query.is_empty() || searchable.contains(&query) {
                entries.push(PaletteEntry {
                    id: project.id.clone(),
                    title: project.name.clone(),
                    group: group.into(),
                    detail: detail.into(),
                    cli_tool: Some(project.cli_tool.clone()),
                    mark: Icon::CliShell,
                    accent: t.accent,
                });
            }
        }
        let toggle_label = if t.is_dark {
            "切换到浅色主题"
        } else {
            "切换到深色主题"
        };
        let toggle_icon = if t.is_dark { Icon::Sun } else { Icon::Moon };
        let shell_tint = cli_brand_style("", t.is_dark).accent;
        let folder_tint = default_folder_color(t.is_dark);
        for (id, title, detail, mark, accent) in [
            ("@terminal", "新建终端标签", "Ctrl+Shift+T", Icon::Terminal, shell_tint),
            ("@project", "新建项目", "Ctrl+N", Icon::Plus, t.accent),
            ("@group", "新建分组", "Ctrl+Shift+N", Icon::FolderPlus, folder_tint),
            ("@snippets", "快捷 Prompt 与指令片段库", "Ctrl+Shift+P", Icon::Bookmark, t.accent),
            ("@toggle-theme", toggle_label, "即时切换", toggle_icon, t.accent),
            ("@settings", "打开设置", "Ctrl+,", Icon::Settings, t.muted),
            ("@quit", "退出 CliDeck", "Ctrl+Shift+Q", Icon::X, t.danger),
        ] {
            if query.is_empty() || format!("{title} {detail}").to_lowercase().contains(&query) {
                entries.push(PaletteEntry {
                    id: id.into(),
                    title: title.into(),
                    group: String::new(),
                    detail: detail.into(),
                    cli_tool: None,
                    mark,
                    accent,
                });
            }
        }
        entries
    }

    pub fn render_palette_shell(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.t();
        let entries = self.palette_entries(cx);
        let empty = entries.is_empty();
        let max_height = (f32::from(window.viewport_size().height) - 220.).max(160.);
        let width = (f32::from(window.viewport_size().width) - 40.).min(580.);
        let mut rows = Vec::new();
        let mut previous_section = None;
        for (index, entry) in entries.into_iter().enumerate() {
            let action = entry.id.starts_with('@');
            if previous_section != Some(action) {
                rows.push(
                    div()
                        .px(px(10.))
                        .pt(px(10.))
                        .pb(px(5.))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.muted)
                        .child(crate::i18n::tr(if action { "快捷操作" } else { "项目" }))
                        .into_any_element(),
                );
                previous_section = Some(action);
            }
            let selected = index == self.palette_index;
            rows.push(
                button(format!("palette-entry-{index}"), "", ButtonStyle::Ghost, t)
                    .relative()
                    .w_full()
                    .h(px(38.))
                    .px(px(10.))
                    .justify_start()
                    .rounded(px(8.))
                    .gap(px(10.))
                    .border_1()
                    .border_color(if selected {
                        t.accent.opacity(0.42)
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(t.text)
                    .when(selected, |s| s.bg(t.accent.opacity(0.11)))
                    .child(match &entry.cli_tool {
                        Some(tool) => div()
                            .w(px(20.))
                            .h(px(20.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(cli_brand_logo(tool, 16.5, t))
                            .into_any_element(),
                        None => div()
                            .w(px(20.))
                            .h(px(20.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(entry.mark, 15., entry.accent))
                            .into_any_element(),
                    })
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_size(px(12.5))
                            .when(selected, |s| s.font_weight(FontWeight::MEDIUM))
                            .child(if action {
                                crate::i18n::tr_cow(&entry.title).into_owned()
                            } else {
                                entry.title
                            }),
                    )
                    .when(!entry.group.is_empty(), |s| {
                        s.child(
                            div()
                                .max_w(px(140.))
                                .min_w_0()
                                .px(px(6.))
                                .py(px(1.))
                                .rounded_full()
                                .bg(t.surface_hover)
                                .text_size(px(9.5))
                                .text_color(t.muted)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(entry.group),
                        )
                    })
                    .child(div().flex_1())
                    .when(action, |s| s.child(kbd(entry.detail.clone(), t)))
                    .when(!action, |s| {
                        s.child(div().text_size(px(10.5)).text_color(t.muted).child(entry.detail))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.palette_index = index;
                        this.execute_palette(false, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        div()
            .absolute()
            .inset_0()
            .bg(rgba(if t.is_dark { 0x00000099 } else { 0x0000004d }))
            .flex()
            .items_start()
            .justify_center()
            .occlude()
            .child(
                div()
                    .id("palette-panel")
                    .mt(px(72.))
                    .w(px(width))
                    .rounded(px(12.))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.border_strong)
                    .shadow_lg()
                    .overflow_hidden()
                    .occlude()
                    .flex()
                    .flex_col()
                    .on_mouse_down_out(
                        cx.listener(|this, _, window, cx| this.close_modal(window, cx)),
                    )
                    .child(
                        div()
                            .h(px(48.))
                            .px(px(14.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .border_b_1()
                            .border_color(t.border_subtle)
                            .child(icon(Icon::Search, 15.5, t.accent))
                            .child(div().flex_1().min_w_0().child(self.palette_search.clone()))
                            .child(kbd("ESC", t)),
                    )
                    .child(
                        div()
                            .id("palette-results")
                            .min_h_0()
                            .max_h(px(max_height))
                            .overflow_y_scroll()
                            .track_scroll(&self.palette_scroll)
                            .p(px(7.))
                            .children(rows)
                            .when(empty, |s| {
                                s.child(
                                    div()
                                        .p(px(30.))
                                        .text_center()
                                        .text_color(t.muted)
                                        .text_size(px(12.))
                                        .child(crate::i18n::tr("没有匹配的项目或动作")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .h(px(34.))
                            .px(px(14.))
                            .flex_shrink_0()
                            .bg(t.pane_header)
                            .border_t_1()
                            .border_color(t.border_subtle)
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(10.5))
                            .text_color(t.muted)
                            .child(icon(Icon::ArrowUp, 10., t.muted))
                            .child(icon(Icon::ArrowDown, 10., t.muted))
                            .child(crate::i18n::tr("选择"))
                            .child(kbd("Enter", t))
                            .child(crate::i18n::tr("打开"))
                            .child(kbd("Shift+Enter", t))
                            .child(crate::i18n::tr("外部终端")),
                    ),
            )
            .into_any_element()
    }

    pub fn execute_palette(&mut self, external: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.palette_entries(cx).get(self.palette_index).cloned() else {
            return;
        };
        self.close_modal(window, cx);
        match entry.id.as_str() {
            "@terminal" => self.new_terminal(cx),
            "@project" => self.open_project(None, None, false, window, cx),
            "@group" => self.open_group(None, None, window, cx),
            "@settings" => self.open_settings(window, cx),
            "@snippets" => self.open_snippets(window, cx),
            "@toggle-theme" => self.toggle_dark_light(cx),
            "@quit" => self.request_quit(cx),
            id => {
                self.state.selected = Some(id.into());
                self.launch(id, external, cx);
            }
        }
    }
}
