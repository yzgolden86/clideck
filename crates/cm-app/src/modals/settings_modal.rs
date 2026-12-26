//! 4-Tab Navigation Settings Center inspired by upstream CLI-Manager's Linear/Raycast layout.
//! Zero manual text inputs: every setting uses structured dropdowns, segmented controls,
//! visual swatch cards, steppers, or switches. Wallpaper is integrated inside Terminal Settings.

use super::{Modal, SelectTarget};
use crate::ui::{
    AppView,
    components::{ButtonStyle, button, icon_button, kbd, switch_knob},
    icons::{Icon, clideck_logo, icon},
    theme::{PALETTES, PaletteSpec, TERMINAL_SCHEMES, Theme, resolve_terminal_colors},
};
use cm_core::settings::{AppSettings, OpenMode};
use gpui::{
    AnyElement, Context, FontWeight, ObjectFit, PathPromptOptions, Window, div, img,
    linear_color_stop, linear_gradient, prelude::*, px, rgb, rgba,
};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsTab {
    Appearance,
    Terminal,
    Workspace,
    BackupAbout,
}

pub(crate) struct SettingsForm {
    pub tab: SettingsTab,
    pub settings: AppSettings,
    pub draft_wallpapers: Vec<String>,
}

fn select_palette(settings: &mut AppSettings, palette: &str) {
    settings.palette = palette.into();
    settings.theme = if AppSettings::palette_is_light(palette) {
        "light"
    } else {
        "dark"
    }
    .into();
}

fn switch_theme_mode(settings: &mut AppSettings, light: bool) {
    settings.theme = if light { "light" } else { "dark" }.into();
    if AppSettings::palette_is_light(&settings.palette) != light {
        settings.palette = if light {
            "emerald-mist"
        } else {
            "terminal-emerald"
        }
        .into();
    }
}

fn settings_section(title: &str, body: impl IntoElement, t: Theme) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .px(px(2.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.muted)
                .child(crate::i18n::tr_cow(title).into_owned()),
        )
        .child(
            div()
                .rounded(px(10.))
                .bg(t.settings_group)
                .border_1()
                .border_color(t.border_subtle)
                .px(px(16.))
                .child(body),
        )
}

fn settings_row(
    title: &str,
    description: &str,
    control: impl IntoElement,
    first: bool,
    t: Theme,
) -> gpui::Div {
    div()
        .py(px(11.))
        .when(!first, |s| s.border_t_1().border_color(t.border_subtle))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text)
                        .child(crate::i18n::tr_cow(title).into_owned()),
                )
                .when(!description.is_empty(), |s| {
                    s.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(t.muted)
                            .child(crate::i18n::tr_cow(description).into_owned()),
                    )
                }),
        )
        .child(div().flex_shrink_0().child(control))
}

impl AppView {
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_at(SettingsTab::Appearance, window, cx);
    }

    pub fn open_settings_at(
        &mut self,
        tab: SettingsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        self.close_modal(window, cx);
        self.modal = Some(Modal::Settings(Box::new(SettingsForm {
            tab,
            settings: self.state.settings.clone(),
            draft_wallpapers: Vec::new(),
        })));
        self.refresh_herdr(cx);
        window.focus(&self.focus);
        cx.notify();
    }

    pub fn ui_font_options(&self, current: &str) -> Vec<(String, String)> {
        let recommended: &[(&str, &str)] = &[
            ("HarmonyOS Sans", "鸿蒙黑体 HarmonyOS Sans（中文锐利推荐）"),
            ("Noto Sans SC", "思源黑体 Noto Sans SC（高清推荐）"),
            ("MiSans", "小米兰亭 MiSans"),
            ("Microsoft YaHei UI", "微软雅黑 UI"),
            ("Segoe UI", "Segoe UI（系统默认）"),
            ("PingFang SC", "苹方 PingFang SC"),
            ("Inter", "Inter"),
            ("Microsoft YaHei", "微软雅黑 Microsoft YaHei"),
        ];
        build_font_options(current, recommended, &self.system_fonts)
    }

    pub fn terminal_font_options(&self, current: &str) -> Vec<(String, String)> {
        let recommended: &[(&str, &str)] = &[
            ("Cascadia Mono", "Cascadia Mono（推荐）"),
            ("JetBrains Mono", "JetBrains Mono（编程推荐）"),
            ("Cascadia Code", "Cascadia Code"),
            ("Maple Mono NF CN", "Maple Mono NF CN（中英等宽）"),
            ("Sarasa Mono SC", "更纱黑体 Sarasa Mono SC"),
            ("Fira Code", "Fira Code"),
            ("Source Code Pro", "Source Code Pro"),
            ("Hack", "Hack"),
            ("Iosevka", "Iosevka"),
            ("Consolas", "Consolas（系统自带）"),
            ("Courier New", "Courier New"),
        ];
        build_font_options(current, recommended, &self.system_fonts)
    }

    fn render_palette_card(
        &self,
        spec: &PaletteSpec,
        active: bool,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = spec.id;
        div()
            .id(gpui::SharedString::from(format!("palette-{id}")))
            .min_w_0()
            .flex()
            .flex_col()
            .rounded(px(9.))
            .border_1()
            .border_color(if active { t.accent } else { t.border })
            .bg(if active { t.accent.opacity(0.06) } else { t.pane })
            .overflow_hidden()
            .cursor_pointer()
            .hover(|s| s.border_color(t.accent))
            .child(
                div()
                    .h(px(46.))
                    .w_full()
                    .p(px(6.))
                    .bg(rgb(spec.stage))
                    .flex()
                    .gap(px(5.))
                    .child(
                        div()
                            .w(px(32.))
                            .h_full()
                            .p(px(4.))
                            .bg(rgb(spec.sidebar))
                            .rounded(px(4.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().w(px(18.)).h(px(3.)).rounded_full().bg(rgb(spec.accent)))
                            .child(
                                div()
                                    .w(px(20.))
                                    .h(px(2.))
                                    .rounded_full()
                                    .bg(rgb(spec.text))
                                    .opacity(0.24),
                            )
                            .child(
                                div()
                                    .w(px(14.))
                                    .h(px(2.))
                                    .rounded_full()
                                    .bg(rgb(spec.text))
                                    .opacity(0.16),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .bg(rgb(spec.pane))
                            .rounded(px(4.))
                            .p(px(5.))
                            .flex()
                            .flex_col()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .child(
                                        div()
                                            .w(px(42.))
                                            .h(px(3.))
                                            .rounded_full()
                                            .bg(rgb(spec.text))
                                            .opacity(0.65),
                                    )
                                    .child(
                                        div()
                                            .w(px(58.))
                                            .h(px(2.))
                                            .rounded_full()
                                            .bg(rgb(spec.text))
                                            .opacity(0.24),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(22.))
                                    .h(px(4.))
                                    .rounded_full()
                                    .bg(rgb(spec.accent)),
                            ),
                    ),
            )
            .child(
                div()
                    .px(px(9.))
                    .py(px(6.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if active { t.accent } else { t.text })
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(crate::i18n::tr(spec.label)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(px(11.))
                                    .text_color(t.muted)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(crate::i18n::tr(spec.description)),
                            ),
                    )
                    .when(active, |s| {
                        s.child(
                            div()
                                .w(px(18.))
                                .h(px(18.))
                                .rounded_full()
                                .bg(t.accent)
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon(Icon::Check, 11., t.accent_fg)),
                        )
                    }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(Modal::Settings(form)) = &mut this.modal {
                    select_palette(&mut form.settings, id);
                }
                this.sync_theme(cx);
            }))
            .into_any_element()
    }

    pub fn render_settings_shell(
        &self,
        f: &SettingsForm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.t();
        let viewport_w = (f32::from(window.viewport_size().width) - 48.).max(640.);
        let viewport_h = (f32::from(window.viewport_size().height) - 72.).max(440.);
        let panel_w = 880.0_f32.min(viewport_w);
        let panel_h = 656.0_f32.min(viewport_h);

        let (page_title, page_desc, page_body) = match f.tab {
            SettingsTab::Appearance => (
                "外观与壁纸",
                "16 套精选深浅主题、界面字体与自定义 GPU 背景壁纸，实时预览",
                self.render_tab_appearance(f, t, cx),
            ),
            SettingsTab::Terminal => (
                "终端设置",
                "配置默认启动方式、Shell、鼠标右键与剪贴板交互、12 套 ANSI 配色与排印光标",
                self.render_tab_terminal(f, t, cx),
            ),
            SettingsTab::Workspace => (
                "工作区与智能体",
                "配置 AI 智能体运行态/子代理监测、侧边栏行为并查看快捷键",
                self.render_tab_workspace(f, t, cx),
            ),
            SettingsTab::BackupAbout => (
                "备份与关于",
                "导出或恢复 JSON 数据备份，查看本地存储目录与版本信息",
                self.render_tab_backup_about(t, cx),
            ),
        };

        let nav_items: &[(&str, SettingsTab, &str, Icon, u32)] = &[
            ("视觉与终端", SettingsTab::Appearance, "外观与壁纸", Icon::Palette, 0xa855f7),
            ("视觉与终端", SettingsTab::Terminal, "终端设置", Icon::Terminal, 0x38bdf8),
            ("工作流", SettingsTab::Workspace, "工作区与智能体", Icon::Bot, 0x60a5fa),
            ("数据与信息", SettingsTab::BackupAbout, "备份与关于", Icon::Database, 0xf59e0b),
        ];

        let mut nav_rows: Vec<AnyElement> = Vec::new();
        let mut last_group = "";
        for &(group, tab, label, mark, tile_hex) in nav_items {
            if group != last_group {
                nav_rows.push(
                    div()
                        .px(px(10.))
                        .pt(px(if last_group.is_empty() { 4. } else { 14. }))
                        .pb(px(5.))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.muted)
                        .child(crate::i18n::tr(group))
                        .into_any_element(),
                );
                last_group = group;
            }
            let active = f.tab == tab;
            let tile_color: gpui::Hsla = rgb(tile_hex).into();
            nav_rows.push(
                div()
                    .id(gpui::SharedString::from(format!("settings-nav-{tab:?}")))
                    .relative()
                    .h(px(34.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .cursor_pointer()
                    .when(active, |s| {
                        s.bg(linear_gradient(
                            90.,
                            linear_color_stop(
                                t.accent.opacity(if t.is_dark { 0.16 } else { 0.12 }),
                                0.,
                            ),
                            linear_color_stop(t.surface_hover.opacity(0.35), 1.),
                        ))
                        .border_1()
                        .border_color(t.accent.opacity(0.24))
                    })
                    .hover(|s| s.bg(t.surface_hover))
                    .when(active, |s| {
                        s.child(
                            div()
                                .absolute()
                                .left_0()
                                .top(px(7.))
                                .bottom(px(7.))
                                .w(px(2.5))
                                .rounded_full()
                                .bg(t.accent),
                        )
                    })
                    .child(
                        div()
                            .w(px(22.))
                            .h(px(22.))
                            .rounded(px(6.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(tile_color.opacity(if t.is_dark { 0.18 } else { 0.14 }))
                            .border_1()
                            .border_color(tile_color.opacity(if active { 0.45 } else { 0.25 }))
                            .child(icon(mark, 13., tile_color)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_size(px(12.5))
                            .when(active, |s| s.font_weight(FontWeight::MEDIUM))
                            .text_color(if active { t.text } else { t.text_secondary })
                            .child(crate::i18n::tr(label)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(Modal::Settings(form)) = &mut this.modal {
                            form.tab = tab;
                            this.dropdown = None;
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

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
                    .id("settings-panel")
                    .w(px(panel_w))
                    .h(px(panel_h))
                    .flex()
                    .flex_row()
                    .rounded(px(13.))
                    .bg(t.settings_canvas)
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
                    // Left Navigation Rail
                    .child(
                        div()
                            .w(px(232.))
                            .h_full()
                            .flex_shrink_0()
                            .bg(t.settings_nav)
                            .border_r_1()
                            .border_color(t.border_subtle)
                            .p(px(12.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .px(px(10.))
                                    .pt(px(4.))
                                    .pb(px(10.))
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(clideck_logo(18.))
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text)
                                            .child(crate::i18n::tr("设置")),
                                    ),
                            )
                            .children(nav_rows),
                    )
                    // Right Content Column
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .bg(t.settings_canvas)
                            // Top Bar
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(26.))
                                    .pt(px(16.))
                                    .pb(px(12.))
                                    .border_b_1()
                                    .border_color(t.border_subtle)
                                    .flex()
                                    .items_start()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.))
                                            .child(
                                                div()
                                                    .text_size(px(16.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(t.text)
                                                    .child(crate::i18n::tr(page_title)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(t.muted)
                                                    .child(crate::i18n::tr(page_desc)),
                                            ),
                                    )
                                    .child(
                                        icon_button("close-settings", Icon::X, "关闭设置", t)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.close_modal(window, cx)
                                            })),
                                    ),
                            )
                            // Scrollable Page Body
                            .child(
                                div()
                                    .id("settings-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .px(px(26.))
                                    .py(px(14.))
                                    .child(page_body),
                            )
                            // Bottom Footer Actions
                            .child(
                                div()
                                    .h(px(52.))
                                    .flex_shrink_0()
                                    .px(px(22.))
                                    .bg(t.pane_header)
                                    .border_t_1()
                                    .border_color(t.border_subtle)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        button("reset-settings", "恢复默认", ButtonStyle::Ghost, t)
                                            .h(px(30.))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(Modal::Settings(form)) = &mut this.modal
                                                {
                                                    form.settings = AppSettings::default();
                                                }
                                                this.sync_theme(cx);
                                            })),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(
                                                button(
                                                    "cancel-settings",
                                                    "取消",
                                                    ButtonStyle::Secondary,
                                                    t,
                                                )
                                                .h(px(30.))
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.close_modal(window, cx)
                                                })),
                                            )
                                            .child(
                                                button(
                                                    "save-settings",
                                                    "保存设置",
                                                    ButtonStyle::Primary,
                                                    t,
                                                )
                                                .h(px(30.))
                                                .px(px(16.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.save_settings_form(window, cx)
                                                })),
                                            ),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_tab_appearance(
        &self,
        f: &SettingsForm,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_light = f.settings.theme == "light";
        let active_id = Theme::from_settings(&f.settings).palette_id;
        let visible_palettes: Vec<&PaletteSpec> = PALETTES
            .iter()
            .filter(|p| p.is_dark != is_light)
            .collect();
        let cols: u16 = 3;
        let row_count = visible_palettes.len().div_ceil(cols as usize) as u16;
        let grid_h = row_count as f32 * 96. + (row_count.saturating_sub(1)) as f32 * 8.;

        let ui_fonts = self.ui_font_options(&f.settings.ui_font_family);
        let ui_font_label = ui_fonts
            .iter()
            .find(|(v, _)| v == &f.settings.ui_font_family)
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| f.settings.ui_font_family.clone());
        let current_ui_font = f.settings.ui_font_family.clone();

        let lang_options: Vec<(String, String)> = crate::i18n::Locale::ALL
            .iter()
            .map(|loc| (loc.code().to_owned(), loc.native_label().to_owned()))
            .collect();
        let current_lang = f.settings.language.clone();
        let lang_label = crate::i18n::Locale::from_code(&current_lang)
            .native_label()
            .to_owned();

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(settings_section(
                "主题与配色",
                div()
                    .flex()
                    .flex_col()
                    .child(settings_row(
                        "界面语言",
                        "切换界面显示语言（支持简体中文、English、繁體中文、日本語，即时生效）",
                        div().w(px(190.)).child(self.select_trigger(
                            "settings-language",
                            SelectTarget::SettingsLanguage,
                            lang_label,
                            Some(icon(Icon::Globe, 13.5, t.accent).into_any_element()),
                            lang_options,
                            current_lang,
                            cx,
                        )),
                        true,
                        t,
                    ))
                    .child(settings_row(
                        "外观模式",
                        "切换深色（10 套）或浅色（6 套）整体界面风格",
                        div()
                            .flex()
                            .p(px(2.))
                            .gap(px(2.))
                            .rounded(px(8.))
                            .bg(t.input_bg)
                            .border_1()
                            .border_color(t.border_subtle)
                            .child(
                                button("mode-dark", "", ButtonStyle::Ghost, t)
                                    .h(px(26.))
                                    .px(px(10.))
                                    .rounded(px(6.))
                                    .when(!is_light, |s| {
                                        s.bg(t.surface).border_color(t.border).text_color(t.text)
                                    })
                                    .child(icon(
                                        Icon::Moon,
                                        12.,
                                        if !is_light { t.accent } else { t.muted },
                                    ))
                                    .child(crate::i18n::tr("深色"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(Modal::Settings(form)) = &mut this.modal {
                                            switch_theme_mode(&mut form.settings, false);
                                        }
                                        this.sync_theme(cx);
                                    })),
                            )
                            .child(
                                button("mode-light", "", ButtonStyle::Ghost, t)
                                    .h(px(26.))
                                    .px(px(10.))
                                    .rounded(px(6.))
                                    .when(is_light, |s| {
                                        s.bg(t.surface).border_color(t.border).text_color(t.text)
                                    })
                                    .child(icon(
                                        Icon::Sun,
                                        12.,
                                        if is_light { t.accent } else { t.muted },
                                    ))
                                    .child(crate::i18n::tr("浅色"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(Modal::Settings(form)) = &mut this.modal {
                                            switch_theme_mode(&mut form.settings, true);
                                        }
                                        this.sync_theme(cx);
                                    })),
                            ),
                        false,
                        t,
                    ))
                    .child(
                        div()
                            .py(px(12.))
                            .border_t_1()
                            .border_color(t.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(px(9.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text)
                                            .child(crate::i18n::tr(if is_light {
                                                "浅色精选配色（6 套）"
                                            } else {
                                                "深色精选配色（10 套）"
                                            })),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(t.muted)
                                            .child(crate::i18n::tr("点击卡片即可全局实时预览")),
                                    ),
                            )
                            .child(
                                div()
                                    .grid()
                                    .grid_cols(cols)
                                    .grid_rows(row_count)
                                    .h(px(grid_h))
                                    .flex_shrink_0()
                                    .gap(px(8.))
                                    .children(visible_palettes.into_iter().map(|spec| {
                                        self.render_palette_card(
                                            spec,
                                            active_id == spec.id,
                                            t,
                                            cx,
                                        )
                                    })),
                            ),
                    ),
                t,
            ))
            .child(settings_section(
                "界面字体",
                settings_row(
                    "界面显示字体",
                    "从本机已安装字体中选择，优先推荐清晰中文字体",
                    div().w(px(230.)).child(self.select_trigger(
                        "settings-ui-font",
                        SelectTarget::SettingsUiFont,
                        ui_font_label,
                        None,
                        ui_fonts,
                        current_ui_font,
                        cx,
                    )),
                    true,
                    t,
                ),
                t,
            ))
            .child(self.render_wallpaper_section(f, t, cx))
            .into_any_element()
    }

    fn render_tab_terminal(
        &self,
        f: &SettingsForm,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let embedded = f.settings.default_open_mode == OpenMode::Embedded;
        let shells = self.shell_options(false);
        let shell_label = shells
            .iter()
            .find(|(k, _)| k == &f.settings.default_shell)
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| format!("{}（当前不可用）", f.settings.default_shell));
        let current_shell = f.settings.default_shell.clone();

        let ext_options: Vec<(String, String)> = vec![
            ("wt".into(), "Windows Terminal (wt)".into()),
            ("pwsh".into(), "PowerShell 7".into()),
            ("powershell".into(), "Windows PowerShell".into()),
            ("cmd".into(), "命令提示符 (CMD)".into()),
        ];
        let ext_label = ext_options
            .iter()
            .find(|(k, _)| k == &f.settings.external_terminal)
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| f.settings.external_terminal.clone());
        let current_ext = f.settings.external_terminal.clone();

        let mut scheme_options: Vec<(String, String)> =
            vec![("follow".into(), "跟随界面主题（推荐）".into())];
        for s in TERMINAL_SCHEMES {
            let tone = crate::i18n::tr(if s.is_dark { "深色" } else { "浅色" });
            let label = crate::i18n::tr_cow(s.label);
            scheme_options.push((s.id.into(), format!("{label} · {tone}")));
        }
        let scheme_label = scheme_options
            .iter()
            .find(|(k, _)| k == &f.settings.terminal_color_scheme)
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| f.settings.terminal_color_scheme.clone());
        let current_scheme = f.settings.terminal_color_scheme.clone();

        let term_fonts = self.terminal_font_options(&f.settings.terminal_font_family);
        let term_font_label = term_fonts
            .iter()
            .find(|(v, _)| v == &f.settings.terminal_font_family)
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| f.settings.terminal_font_family.clone());
        let current_term_font = f.settings.terminal_font_family.clone();

        let size_options: Vec<(String, String)> = (22..=44)
            .map(|half| {
                let val = half as f32 * 0.5;
                let key = format!("{val:.1}");
                (key.clone(), format!("{key} px"))
            })
            .collect();
        let current_size_key = format!("{:.1}", f.settings.terminal_font_size);

        let lh_options: Vec<(String, String)> = vec![
            ("1.10".into(), "紧凑 1.10×".into()),
            ("1.22".into(), "标准 1.22×".into()),
            ("1.38".into(), "宽松 1.38×".into()),
            ("1.55".into(), "舒适 1.55×".into()),
        ];
        let lh_key = format!("{:.2}", f.settings.terminal_line_height);
        let lh_label = lh_options
            .iter()
            .find(|(k, _)| k == &lh_key)
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| format!("{:.2}×", f.settings.terminal_line_height));

        let cursor_style = f.settings.terminal_cursor_style.as_str();
        let preview_colors = resolve_terminal_colors(&f.settings, t);

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(settings_section(
                "启动方式与 Shell",
                div()
                    .flex()
                    .flex_col()
                    .child(settings_row(
                        "默认打开方式",
                        "双击侧边栏项目时的默认启动目标",
                        div()
                            .flex()
                            .p(px(2.))
                            .gap(px(2.))
                            .rounded(px(8.))
                            .bg(t.input_bg)
                            .border_1()
                            .border_color(t.border_subtle)
                            .child(
                                button("open-embedded", "内置终端", ButtonStyle::Ghost, t)
                                    .h(px(26.))
                                    .px(px(12.))
                                    .rounded(px(6.))
                                    .when(embedded, |s| {
                                        s.bg(t.surface).border_color(t.border).text_color(t.text)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(Modal::Settings(form)) = &mut this.modal {
                                            form.settings.default_open_mode = OpenMode::Embedded;
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                button("open-external", "外部终端", ButtonStyle::Ghost, t)
                                    .h(px(26.))
                                    .px(px(12.))
                                    .rounded(px(6.))
                                    .when(!embedded, |s| {
                                        s.bg(t.surface).border_color(t.border).text_color(t.text)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(Modal::Settings(form)) = &mut this.modal {
                                            form.settings.default_open_mode = OpenMode::External;
                                        }
                                        cx.notify();
                                    })),
                            ),
                        true,
                        t,
                    ))
                    .child(settings_row(
                        "默认 Shell 环境",
                        "自动探测本机可用的 PowerShell / CMD / Git Bash / WSL",
                        div().w(px(230.)).child(self.select_trigger(
                            "settings-shell",
                            SelectTarget::SettingsShell,
                            shell_label,
                            None,
                            shells,
                            current_shell,
                            cx,
                        )),
                        false,
                        t,
                    ))
                    .child(settings_row(
                        "外部终端程序",
                        "使用外部终端打开或 Shift+Enter 时拉起的程序",
                        div().w(px(230.)).child(self.select_trigger(
                            "settings-external",
                            SelectTarget::SettingsExternal,
                            ext_label,
                            None,
                            ext_options,
                            current_ext,
                            cx,
                        )),
                        false,
                        t,
                    )),
                t,
            ))
            .child(settings_section(
                "鼠标与剪贴板交互",
                div()
                    .flex()
                    .flex_col()
                    .child(settings_row(
                        "终端右键行为",
                        "弹出菜单支持复制/粘贴/全选/查找/分屏等；智能或粘贴模式下按 Shift+右键 仍可呼出菜单",
                        div()
                            .flex()
                            .p(px(2.))
                            .gap(px(2.))
                            .rounded(px(8.))
                            .bg(t.input_bg)
                            .border_1()
                            .border_color(t.border_subtle)
                            .children(
                                [
                                    ("menu", "弹出菜单"),
                                    ("smart", "智能复制/粘贴"),
                                    ("paste", "直接粘贴"),
                                ]
                                .into_iter()
                                .map(|(val, label)| {
                                    let active = f.settings.right_click_action == val;
                                    button(
                                        format!("right-click-{val}"),
                                        label,
                                        ButtonStyle::Ghost,
                                        t,
                                    )
                                    .h(px(26.))
                                    .px(px(10.))
                                    .rounded(px(6.))
                                    .text_size(px(11.5))
                                    .when(active, |s| {
                                        s.bg(t.surface)
                                            .border_color(t.border)
                                            .text_color(t.text)
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(Modal::Settings(form)) = &mut this.modal {
                                            form.settings.right_click_action = val.into();
                                        }
                                        cx.notify();
                                    }))
                                }),
                            ),
                        true,
                        t,
                    ))
                    .child(settings_row(
                        "点击定位输入光标",
                        "在当前输入行轻点即可移动光标（拖动仍正常框选复制，点击上方输出区不触发）",
                        div()
                            .flex()
                            .p(px(2.))
                            .gap(px(2.))
                            .rounded(px(8.))
                            .bg(t.input_bg)
                            .border_1()
                            .border_color(t.border_subtle)
                            .children(
                                [
                                    ("click", "左键点击"),
                                    ("alt-click", "Alt + 左键"),
                                    ("off", "禁用"),
                                ]
                                .into_iter()
                                .map(|(val, label)| {
                                    let active = f.settings.click_move_cursor == val;
                                    button(
                                        format!("click-cursor-{val}"),
                                        label,
                                        ButtonStyle::Ghost,
                                        t,
                                    )
                                    .h(px(26.))
                                    .px(px(10.))
                                    .rounded(px(6.))
                                    .text_size(px(11.5))
                                    .when(active, |s| {
                                        s.bg(t.surface)
                                            .border_color(t.border)
                                            .text_color(t.text)
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(Modal::Settings(form)) = &mut this.modal {
                                            form.settings.click_move_cursor = val.into();
                                        }
                                        cx.notify();
                                    }))
                                }),
                            ),
                        false,
                        t,
                    ))
                    .child(settings_row(
                        "选中文本自动复制",
                        "在终端内用鼠标滑动选中或双击选词后自动复制到剪贴板",
                        div()
                            .id("toggle-copy-on-select")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(Modal::Settings(form)) = &mut this.modal {
                                    form.settings.copy_on_select = !form.settings.copy_on_select;
                                }
                                cx.notify();
                            }))
                            .child(switch_knob(f.settings.copy_on_select, t)),
                        false,
                        t,
                    ))
                    .child(settings_row(
                        "终端历史指令隔离",
                        "控制 PowerShell / Git Bash 中按 ↑ 回看历史命令的范围（默认仅本次标签页有效，不串台、不写盘）",
                        div()
                            .flex()
                            .p(px(2.))
                            .gap(px(2.))
                            .rounded(px(8.))
                            .bg(t.input_bg)
                            .border_1()
                            .border_color(t.border_subtle)
                            .children(
                                [
                                    ("session", "仅本次标签页"),
                                    ("project", "按项目隔离"),
                                    ("global", "系统全局"),
                                ]
                                .into_iter()
                                .map(|(val, label)| {
                                    let active = f.settings.terminal_history_mode == val;
                                    button(
                                        format!("history-mode-{val}"),
                                        label,
                                        ButtonStyle::Ghost,
                                        t,
                                    )
                                    .h(px(26.))
                                    .px(px(10.))
                                    .rounded(px(6.))
                                    .text_size(px(11.5))
                                    .when(active, |s| {
                                        s.bg(t.surface)
                                            .border_color(t.border)
                                            .text_color(t.text)
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(Modal::Settings(form)) = &mut this.modal {
                                            form.settings.terminal_history_mode = val.into();
                                        }
                                        cx.notify();
                                    }))
                                }),
                            ),
                        false,
                        t,
                    )),
                t,
            ))
            .child(settings_section(
                "终端配色、排印与实时预览",
                div()
                    .flex()
                    .flex_col()
                    .child(settings_row(
                        "终端 ANSI 配色方案",
                        "可独立于界面主题选择 12 套精选终端色板",
                        div().w(px(230.)).child(self.select_trigger(
                            "settings-term-scheme",
                            SelectTarget::SettingsTermScheme,
                            scheme_label,
                            None,
                            scheme_options,
                            current_scheme,
                            cx,
                        )),
                        true,
                        t,
                    ))
                    .child(settings_row(
                        "终端等宽字体",
                        "推荐 Cascadia Mono / JetBrains Mono / Consolas",
                        div().w(px(230.)).child(self.select_trigger(
                            "settings-term-font",
                            SelectTarget::SettingsTermFont,
                            term_font_label,
                            None,
                            term_fonts,
                            current_term_font,
                            cx,
                        )),
                        false,
                        t,
                    ))
                    .child(settings_row(
                        "终端字号与行高",
                        "下拉选择或微调字号，按需切换终端行距",
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                icon_button("font-size-dec", Icon::Minus, "减小字号", t)
                                    .w(px(28.))
                                    .h(px(30.))
                                    .border_1()
                                    .border_color(t.border)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(Modal::Settings(form)) = &mut this.modal {
                                            form.settings.terminal_font_size =
                                                (form.settings.terminal_font_size - 0.5)
                                                    .clamp(11.0, 22.0);
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(div().w(px(94.)).child(self.select_trigger(
                                "settings-term-size",
                                SelectTarget::SettingsTermFontSize,
                                format!("{current_size_key} px"),
                                None,
                                size_options,
                                current_size_key,
                                cx,
                            )))
                            .child(
                                icon_button("font-size-inc", Icon::Plus, "增大字号", t)
                                    .w(px(28.))
                                    .h(px(30.))
                                    .border_1()
                                    .border_color(t.border)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(Modal::Settings(form)) = &mut this.modal {
                                            form.settings.terminal_font_size =
                                                (form.settings.terminal_font_size + 0.5)
                                                    .clamp(11.0, 22.0);
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(div().w(px(140.)).child(self.select_trigger(
                                "settings-line-height",
                                SelectTarget::SettingsLineHeight,
                                lh_label,
                                None,
                                lh_options,
                                lh_key,
                                cx,
                            ))),
                        false,
                        t,
                    ))
                    .child(settings_row(
                        "光标样式",
                        "终端默认光标形状（支持方块、竖线与下划线）",
                        div()
                            .flex()
                            .p(px(2.))
                            .gap(px(2.))
                            .rounded(px(8.))
                            .bg(t.input_bg)
                            .border_1()
                            .border_color(t.border_subtle)
                            .children([
                                ("block", "方块"),
                                ("beam", "竖线"),
                                ("underline", "下划线"),
                            ].into_iter().map(|(val, label)| {
                                let active = cursor_style == val;
                                button(format!("cursor-{val}"), label, ButtonStyle::Ghost, t)
                                    .h(px(26.))
                                    .px(px(11.))
                                    .rounded(px(6.))
                                    .when(active, |s| {
                                        s.bg(t.surface).border_color(t.border).text_color(t.text)
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(Modal::Settings(form)) = &mut this.modal {
                                            form.settings.terminal_cursor_style = val.into();
                                        }
                                        this.sync_theme(cx);
                                    }))
                            })),
                        false,
                        t,
                    ))
                    // Unified Live Terminal + Wallpaper Preview Card
                    .child(
                        div()
                            .py(px(10.))
                            .border_t_1()
                            .border_color(t.border_subtle)
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .rounded(px(9.))
                                    .overflow_hidden()
                                    .bg(preview_colors.bg)
                                    .border_1()
                                    .border_color(t.border)
                                    .when_some(self.resolve_wallpaper_path(&f.settings), |s, path| {
                                        s.child(
                                            img(path)
                                                .absolute()
                                                .inset_0()
                                                .size_full()
                                                .object_fit(if f.settings.bg_fit == "contain" {
                                                    ObjectFit::Contain
                                                } else {
                                                    ObjectFit::Cover
                                                })
                                                .opacity(f.settings.bg_opacity.clamp(0.05, 1.0)),
                                        )
                                        .child(
                                            div()
                                                .absolute()
                                                .inset_0()
                                                .bg(preview_colors
                                                    .bg
                                                    .opacity(f.settings.bg_darken.clamp(0.0, 0.95))),
                                        )
                                    })
                                    .child(
                                        div()
                                            .relative()
                                            .p(px(12.))
                                            .flex()
                                            .flex_col()
                                            .gap(px(5.))
                                            .font(gpui::font(f.settings.terminal_font_family.clone()))
                                            .text_size(px(f.settings.terminal_font_size.clamp(11., 17.)))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(7.))
                                                    .child(
                                                        div()
                                                            .text_color(preview_colors.ansi[2])
                                                            .font_weight(FontWeight::BOLD)
                                                            .child("❯"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_color(preview_colors.fg)
                                                            .child("claude"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_color(preview_colors.ansi[4])
                                                            .child("main"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_color(preview_colors.ansi[5])
                                                            .child("⚡ 2 agents"),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(8.))
                                                    .child(
                                                        div()
                                                            .text_color(preview_colors.ansi[2])
                                                            .child("✓ Ready"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_color(preview_colors.ansi[6])
                                                            .child(crate::i18n::tr("中文等宽 0123456789")),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_color(preview_colors.ansi[3])
                                                            .child("WARN"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_color(preview_colors.ansi[1])
                                                            .child("ERR"),
                                                    ),
                                            ),
                                    ),
                            ),
                    ),
                t,
            ))
            .into_any_element()
    }

    fn render_wallpaper_section(
        &self,
        f: &SettingsForm,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let enabled = f.settings.bg_enabled;
        let fill_workspace = f.settings.bg_fill_workspace;
        let bg_fit = f.settings.bg_fit.as_str();

        let opacity_options: Vec<(String, String)> = [15, 25, 35, 50, 65, 80, 100]
            .into_iter()
            .map(|pct| (format!("{:.2}", pct as f32 / 100.0), format!("{pct}%")))
            .collect();
        let opacity_pct = (f.settings.bg_opacity * 100.0).round() as i32;
        let opacity_key = format!("{:.2}", f.settings.bg_opacity);

        let darken_options: Vec<(String, String)> = [0, 15, 30, 45, 60, 75, 85]
            .into_iter()
            .map(|pct| (format!("{:.2}", pct as f32 / 100.0), format!("{pct}%")))
            .collect();
        let darken_pct = (f.settings.bg_darken * 100.0).round() as i32;
        let darken_key = format!("{:.2}", f.settings.bg_darken);

        let image_name = if f.settings.bg_image_path.trim().is_empty() {
            "尚未选择本地壁纸图片（支持 PNG / JPG / WebP / GIF）".to_string()
        } else {
            Path::new(&f.settings.bg_image_path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| f.settings.bg_image_path.clone())
        };

        settings_section(
            "自定义背景壁纸",
            div()
                .flex()
                .flex_col()
                .child(settings_row(
                    "启用自定义壁纸",
                    "使用本地图片作为终端 GPU 背景层，支持 PNG / JPG / WebP / GIF",
                    div()
                        .id("toggle-bg-enabled")
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(Modal::Settings(form)) = &mut this.modal {
                                form.settings.bg_enabled = !form.settings.bg_enabled;
                            }
                            this.sync_theme(cx);
                        }))
                        .child(switch_knob(enabled, t)),
                    true,
                    t,
                ))
                .child(settings_row(
                    "壁纸图片文件",
                    &image_name,
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            button("pick-wallpaper", "", ButtonStyle::Secondary, t)
                                .h(px(30.))
                                .child(icon(Icon::Image, 13., t.accent))
                                .child(crate::i18n::tr("选择图片…"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.pick_wallpaper_image(cx)
                                })),
                        )
                        .when(!f.settings.bg_image_path.trim().is_empty(), |s| {
                            s.child(
                                button("clear-wallpaper", "", ButtonStyle::Ghost, t)
                                    .h(px(30.))
                                    .text_color(t.danger)
                                    .child(icon(Icon::Trash, 12.5, t.danger))
                                    .child(crate::i18n::tr("移除"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(Modal::Settings(form)) = &mut this.modal {
                                            form.settings.bg_image_path.clear();
                                            form.settings.bg_enabled = false;
                                        }
                                        this.sync_theme(cx);
                                    })),
                            )
                        }),
                    false,
                    t,
                ))
                .when(enabled, |s| {
                    let preview_path = self.resolve_wallpaper_path(&f.settings);
                    let preview_opacity = f.settings.bg_opacity.clamp(0.05, 1.0);
                    let preview_darken = f.settings.bg_darken.clamp(0.0, 0.95);
                    s.when_some(preview_path, |s, path| {
                        s.child(
                            div()
                                .py(px(8.))
                                .border_t_1()
                                .border_color(t.border_subtle)
                                .child(
                                    div()
                                        .relative()
                                        .w_full()
                                        .h(px(108.))
                                        .rounded(px(9.))
                                        .overflow_hidden()
                                        .border_1()
                                        .border_color(t.border)
                                        .bg(t.pane)
                                        .child(
                                            img(path)
                                                .absolute()
                                                .inset_0()
                                                .size_full()
                                                .object_fit(if bg_fit == "contain" {
                                                    ObjectFit::Contain
                                                } else {
                                                    ObjectFit::Cover
                                                })
                                                .opacity(preview_opacity),
                                        )
                                        .child(
                                            div()
                                                .absolute()
                                                .inset_0()
                                                .bg(t.pane.opacity(preview_darken)),
                                        )
                                        .child(
                                            div()
                                                .relative()
                                                .size_full()
                                                .p(px(12.))
                                                .flex()
                                                .flex_col()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(5.))
                                                        .child(
                                                            div()
                                                                .px(px(6.))
                                                                .py(px(1.5))
                                                                .rounded_full()
                                                                .bg(t.surface.opacity(0.85))
                                                                .border_1()
                                                                .border_color(t.border_subtle)
                                                                .text_size(px(9.5))
                                                                .text_color(t.text_secondary)
                                                                .child(crate::i18n::tr("壁纸实时预览")),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .font_family("Cascadia Mono")
                                                        .text_size(px(11.))
                                                        .text_color(t.text)
                                                        .child("PS E:\\Dev\\clideck> claude --resume"),
                                                ),
                                        ),
                                ),
                        )
                    })
                    .child(settings_row(
                        "铺满整个右侧工作区",
                        "开启后壁纸覆盖整个工作区底板；关闭时仅应用于终端窗格内部",
                        div()
                            .id("toggle-bg-fill")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(Modal::Settings(form)) = &mut this.modal {
                                    form.settings.bg_fill_workspace =
                                        !form.settings.bg_fill_workspace;
                                }
                                this.sync_theme(cx);
                            }))
                            .child(switch_knob(fill_workspace, t)),
                        false,
                        t,
                    ))
                    .child(settings_row(
                        "图片适配方式",
                        "铺满裁剪无黑边，完整显示保留原图构图",
                        div()
                            .flex()
                            .p(px(2.))
                            .gap(px(2.))
                            .rounded(px(8.))
                            .bg(t.input_bg)
                            .border_1()
                            .border_color(t.border_subtle)
                            .children([("cover", "铺满裁剪"), ("contain", "完整显示")].into_iter().map(
                                |(val, label)| {
                                    let active = bg_fit == val;
                                    button(format!("bg-fit-{val}"), label, ButtonStyle::Ghost, t)
                                        .h(px(26.))
                                        .px(px(12.))
                                        .rounded(px(6.))
                                        .when(active, |s| {
                                            s.bg(t.surface)
                                                .border_color(t.border)
                                                .text_color(t.text)
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(Modal::Settings(form)) = &mut this.modal {
                                                form.settings.bg_fit = val.into();
                                            }
                                            this.sync_theme(cx);
                                        }))
                                },
                            )),
                        false,
                        t,
                    ))
                    .child(settings_row(
                        "壁纸透明度与文字遮罩",
                        "左：图片透明度（推荐 25–50%）；右：文字可读性遮罩",
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(
                                        icon_button("bg-op-dec", Icon::Minus, "降低透明度", t)
                                            .w(px(24.))
                                            .h(px(28.))
                                            .border_1()
                                            .border_color(t.border)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(Modal::Settings(form)) = &mut this.modal {
                                                    form.settings.bg_opacity =
                                                        (form.settings.bg_opacity - 0.05)
                                                            .clamp(0.05, 1.0);
                                                }
                                                this.sync_theme(cx);
                                            })),
                                    )
                                    .child(div().w(px(74.)).child(self.select_trigger(
                                        "settings-bg-opacity",
                                        SelectTarget::SettingsBgOpacity,
                                        format!("{opacity_pct}%"),
                                        None,
                                        opacity_options,
                                        opacity_key,
                                        cx,
                                    )))
                                    .child(
                                        icon_button("bg-op-inc", Icon::Plus, "提高透明度", t)
                                            .w(px(24.))
                                            .h(px(28.))
                                            .border_1()
                                            .border_color(t.border)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(Modal::Settings(form)) = &mut this.modal {
                                                    form.settings.bg_opacity =
                                                        (form.settings.bg_opacity + 0.05)
                                                            .clamp(0.05, 1.0);
                                                }
                                                this.sync_theme(cx);
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(
                                        icon_button("bg-dk-dec", Icon::Minus, "减弱遮罩", t)
                                            .w(px(24.))
                                            .h(px(28.))
                                            .border_1()
                                            .border_color(t.border)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(Modal::Settings(form)) = &mut this.modal {
                                                    form.settings.bg_darken =
                                                        (form.settings.bg_darken - 0.05)
                                                            .clamp(0.0, 0.95);
                                                }
                                                this.sync_theme(cx);
                                            })),
                                    )
                                    .child(div().w(px(74.)).child(self.select_trigger(
                                        "settings-bg-darken",
                                        SelectTarget::SettingsBgDarken,
                                        format!("{darken_pct}%"),
                                        None,
                                        darken_options,
                                        darken_key,
                                        cx,
                                    )))
                                    .child(
                                        icon_button("bg-dk-inc", Icon::Plus, "加强遮罩", t)
                                            .w(px(24.))
                                            .h(px(28.))
                                            .border_1()
                                            .border_color(t.border)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(Modal::Settings(form)) = &mut this.modal {
                                                    form.settings.bg_darken =
                                                        (form.settings.bg_darken + 0.05)
                                                            .clamp(0.0, 0.95);
                                                }
                                                this.sync_theme(cx);
                                            })),
                                    ),
                            ),
                        false,
                        t,
                    ))
                }),
            t,
        )
        .into_any_element()
    }

    fn render_tab_workspace(
        &self,
        f: &SettingsForm,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width_options: Vec<(String, String)> = vec![
            ("230".into(), "紧凑（230 px）".into()),
            ("260".into(), "标准（260 px · 推荐）".into()),
            ("290".into(), "宽敞（290 px）".into()),
            ("330".into(), "超宽（330 px）".into()),
        ];
        let current_width = format!("{:.0}", f.settings.sidebar_width);
        let width_label = width_options
            .iter()
            .find(|(k, _)| k == &current_width)
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| format!("{current_width} px"));

        let hook_desc = match self.workspace.hook_port() {
            Some(port) => match crate::i18n::current_locale() {
                crate::i18n::Locale::En => format!(
                    "Listening on 127.0.0.1:{port} · Auto-tracks Claude/Codex hooks for subagents & approvals plus zero-config output detection"
                ),
                crate::i18n::Locale::ZhTw => format!(
                    "已監聽 127.0.0.1:{port} · 自動相容 Claude/Codex Hook 上報子代理與審批狀態，並疊加零設定終端機識別"
                ),
                crate::i18n::Locale::Ja => format!(
                    "127.0.0.1:{port} で待受中 · Claude/Codex Hook とゼロ設定ターミナル監視でサブエージェント・承認状態を追跡"
                ),
                crate::i18n::Locale::ZhCn => format!(
                    "已监听 127.0.0.1:{port} · 自动兼容 Claude/Codex Hook 上报子代理与审批状态，并叠加零配置终端识别"
                ),
            },
            None => crate::i18n::tr(
                "开启后启动轻量本地 Hook 监听并自动注入 CLIDECK_* / CLI_MANAGER_NOTIFY_* 环境变量",
            )
            .into(),
        };

        let shortcuts = [
            ("终端内多行输入换行（不提交）", "Shift+Enter"),
            ("拖拽标签到窗格边缘", "将已有运行中标签拆分为分屏"),
            ("查找当前终端输出", "Ctrl+Shift+F"),
            ("快捷面板（搜索项目与动作）", "Ctrl+P"),
            ("快捷 Prompt 与指令片段库", "Ctrl+Shift+P"),
            ("新建终端标签 / 关闭标签", "Ctrl+Shift+T / Ctrl+Shift+W"),
            ("左右分屏 / 上下分屏", "Ctrl+Shift+D / Ctrl+Shift+E"),
            ("直达第 1–9 个标签 / 切侧栏", "Ctrl+1..9 / Ctrl+B"),
            ("切换标签页 / 缩放字号", "Ctrl+Tab / Ctrl+= / Ctrl+-"),
            ("安全退出 CliDeck", "Ctrl+Shift+Q"),
        ];

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(settings_section(
                "AI 智能体与侧边栏",
                div()
                    .flex()
                    .flex_col()
                    .child(settings_row(
                        "智能体运行态与子代理监测",
                        &hook_desc,
                        div()
                            .id("toggle-agent-hooks")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(Modal::Settings(form)) = &mut this.modal {
                                    form.settings.enable_agent_hooks =
                                        !form.settings.enable_agent_hooks;
                                }
                                cx.notify();
                            }))
                            .child(switch_knob(f.settings.enable_agent_hooks, t)),
                        true,
                        t,
                    ))
                    .child(settings_row(
                        "后台完成时任务栏图标高亮提醒",
                        "后台智能体进入完成、待确认或异常状态时高亮任务栏图标",
                        div()
                            .id("toggle-taskbar-flash-on-notify")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(Modal::Settings(form)) = &mut this.modal {
                                    form.settings.taskbar_flash_on_notify =
                                        !form.settings.taskbar_flash_on_notify;
                                }
                                cx.notify();
                            }))
                            .child(switch_knob(f.settings.taskbar_flash_on_notify, t)),
                        false,
                        t,
                    ))
                    .child(settings_row(
                        "启动时自动恢复上次工作区布局",
                        "重启 CliDeck 时自动还原上次打开的项目标签与分屏比例",
                        div()
                            .id("toggle-auto-restore-workspace")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(Modal::Settings(form)) = &mut this.modal {
                                    form.settings.auto_restore_workspace = !form.settings.auto_restore_workspace;
                                }
                                cx.notify();
                            }))
                            .child(switch_knob(f.settings.auto_restore_workspace, t)),
                        false,
                        t,
                    ))
                    .child(settings_row(
                        "显示 Git 分支标签",
                        "在项目树与底部状态栏展示当前 Git 分支（直读 .git/HEAD，零额外进程）",
                        div()
                            .id("toggle-git-branch")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(Modal::Settings(form)) = &mut this.modal {
                                    form.settings.show_git_branch = !form.settings.show_git_branch;
                                }
                                cx.notify();
                            }))
                            .child(switch_knob(f.settings.show_git_branch, t)),
                        false,
                        t,
                    ))
                    .child(settings_row(
                        "侧边栏默认宽度",
                        "可直接拖动分隔线，或在此选择常用预设宽度",
                        div().w(px(210.)).child(self.select_trigger(
                            "settings-sidebar-width",
                            SelectTarget::SettingsSidebarWidth,
                            width_label,
                            None,
                            width_options,
                            current_width,
                            cx,
                        )),
                        false,
                        t,
                    ))
                    .child(settings_row(
                        "点击关闭按钮 (X) 行为",
                        "防止误点右上角关闭按钮中断终端与智能体会话（按 Ctrl+Shift+Q 可随时主动退出）",
                        div()
                            .flex()
                            .p(px(2.))
                            .gap(px(2.))
                            .rounded(px(8.))
                            .bg(t.input_bg)
                            .border_1()
                            .border_color(t.border_subtle)
                            .children(
                                [
                                    ("ask", "每次询问"),
                                    ("minimize", "最小化窗口"),
                                    ("exit", "直接退出"),
                                ]
                                .into_iter()
                                .map(|(val, label)| {
                                    let active = f.settings.close_action == val;
                                    button(
                                        format!("close-action-{val}"),
                                        label,
                                        ButtonStyle::Ghost,
                                        t,
                                    )
                                    .h(px(26.))
                                    .px(px(10.))
                                    .rounded(px(6.))
                                    .text_size(px(11.5))
                                    .when(active, |s| {
                                        s.bg(t.surface)
                                            .border_color(t.border)
                                            .text_color(t.text)
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(Modal::Settings(form)) = &mut this.modal {
                                            form.settings.close_action = val.into();
                                        }
                                        cx.notify();
                                    }))
                                }),
                            ),
                        false,
                        t,
                    )),
                t,
            ))
            .child(settings_section(
                "高频操作与快捷键",
                div()
                    .flex()
                    .flex_col()
                    .children(shortcuts.iter().enumerate().map(|(i, &(label, keys))| {
                        div()
                            .py(px(8.))
                            .when(i > 0, |s| s.border_t_1().border_color(t.border_subtle))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(t.text_secondary)
                                    .child(crate::i18n::tr(label)),
                            )
                            .child(kbd(crate::i18n::tr(keys), t))
                    })),
                t,
            ))
            .into_any_element()
    }

    fn render_tab_backup_about(&self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let data_dir = self.state.paths.data_dir.clone();
        let data_dir_display = data_dir.display().to_string();
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(settings_section(
                "数据备份与存储",
                div()
                    .flex()
                    .flex_col()
                    .child(settings_row(
                        "JSON 配置备份",
                        "导出全部项目与分组配置，或从备份文件完整恢复",
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                button("json-export", "", ButtonStyle::Secondary, t)
                                    .h(px(30.))
                                    .child(icon(Icon::Copy, 13., t.muted))
                                    .child(crate::i18n::tr("导出备份"))
                                    .on_click(cx.listener(|this, _, _, cx| this.export_backup(cx))),
                            )
                            .child(
                                button("json-import", "", ButtonStyle::Secondary, t)
                                    .h(px(30.))
                                    .child(icon(Icon::RotateCw, 13., t.muted))
                                    .child(crate::i18n::tr("恢复备份…"))
                                    .on_click(cx.listener(|this, _, _, cx| this.pick_backup_json(cx))),
                            ),
                        true,
                        t,
                    ))
                    .child(settings_row(
                        "本地数据目录",
                        &data_dir_display,
                        button("open-data-dir", "", ButtonStyle::Secondary, t)
                            .h(px(30.))
                            .child(icon(Icon::FolderSearch, 13., t.muted))
                            .child(crate::i18n::tr("打开目录"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let _ = std::fs::create_dir_all(&data_dir);
                                let result = cm_pty::external::open_in_explorer(&data_dir);
                                this.changed(result, cx);
                            })),
                        false,
                        t,
                    )),
                t,
            ))
            .child(settings_section(
                "关于 CliDeck",
                div()
                    .py(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(clideck_logo(50.))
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
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(15.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text)
                                            .child("CliDeck"),
                                    )
                                    .child(
                                        div()
                                            .px(px(6.))
                                            .py(px(1.))
                                            .rounded_full()
                                            .bg(t.accent_soft)
                                            .text_size(px(10.))
                                            .text_color(t.accent)
                                            .child(format!("v{}", crate::updater::CURRENT_VERSION)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(t.muted)
                                    .child(crate::i18n::tr("轻量原生 GPU 多项目与 AI CLI 终端工作台 · Pure Rust + GPUI + ConPTY")),
                            ),
                    ),
                t,
            ))
            .child(settings_section(
                "软件更新",
                {
                    let locale = crate::i18n::current_locale();
                    let cur_v = crate::updater::CURRENT_VERSION;
                    let (status_text, btn_label, open_modal) = match &self.update_state {
                        crate::updater::UpdateState::Checking => (
                            crate::i18n::tr("正在连接 GitHub 检查最新版本…").to_string(),
                            "检查中…",
                            false,
                        ),
                        crate::updater::UpdateState::UpToDate => (
                            match locale {
                                crate::i18n::Locale::En => format!("Already on latest version v{cur_v}"),
                                crate::i18n::Locale::ZhTw => format!("目前已是最新版本 v{cur_v}"),
                                crate::i18n::Locale::Ja => format!("最新バージョン v{cur_v} を使用中"),
                                crate::i18n::Locale::ZhCn => format!("当前已是最新版本 v{cur_v}"),
                            },
                            "重新检查",
                            false,
                        ),
                        crate::updater::UpdateState::Available(info) => (
                            match locale {
                                crate::i18n::Locale::En => format!("New version v{} available (current v{cur_v})", info.version),
                                crate::i18n::Locale::ZhTw => format!("發現新版本 v{}（目前 v{cur_v}）", info.version),
                                crate::i18n::Locale::Ja => format!("新バージョン v{} が利用可能（現在 v{cur_v}）", info.version),
                                crate::i18n::Locale::ZhCn => format!("发现新版本 v{}（当前 v{cur_v}）", info.version),
                            },
                            "查看并更新",
                            true,
                        ),
                        crate::updater::UpdateState::Downloading { info, progress } => {
                            let pct = progress
                                .percent()
                                .map(|p| format!("{p}% · "))
                                .unwrap_or_default();
                            let bytes = match progress.total_bytes {
                                Some(total) => format!(
                                    "{} / {}",
                                    crate::updater::format_bytes(progress.downloaded_bytes),
                                    crate::updater::format_bytes(total)
                                ),
                                None => crate::updater::format_bytes(progress.downloaded_bytes),
                            };
                            (
                                match locale {
                                    crate::i18n::Locale::En => format!("Downloading v{} ({pct}{bytes})…", info.version),
                                    crate::i18n::Locale::ZhTw => format!("正在下載 v{}（{pct}{bytes}）…", info.version),
                                    crate::i18n::Locale::Ja => format!("v{} をダウンロード中（{pct}{bytes}）…", info.version),
                                    crate::i18n::Locale::ZhCn => format!("正在下载 v{}（{pct}{bytes}）…", info.version),
                                },
                                "查看进度",
                                true,
                            )
                        }
                        crate::updater::UpdateState::ReadyToInstall { info, .. } => (
                            match locale {
                                crate::i18n::Locale::En => format!("v{} installer ready — click to confirm installation", info.version),
                                crate::i18n::Locale::ZhTw => format!("v{} 安裝包已就緒，點擊確認後安裝", info.version),
                                crate::i18n::Locale::Ja => format!("v{} インストーラー準備完了・クリックしてインストール", info.version),
                                crate::i18n::Locale::ZhCn => format!("v{} 安装包已就绪，点击确认后安装", info.version),
                            },
                            "立即安装",
                            true,
                        ),
                        crate::updater::UpdateState::Error(err) => (err.clone(), "重试检查", false),
                        crate::updater::UpdateState::Idle => (
                            match locale {
                                crate::i18n::Locale::En => format!("Version v{cur_v} · Source: GitHub Releases"),
                                crate::i18n::Locale::ZhTw => format!("目前版本 v{cur_v} · 來源 GitHub Releases"),
                                crate::i18n::Locale::Ja => format!("現在のバージョン v{cur_v} · 配布元 GitHub Releases"),
                                crate::i18n::Locale::ZhCn => format!("当前版本 v{cur_v} · 来源 GitHub Releases"),
                            },
                            "检查更新",
                            false,
                        ),
                    };
                    let herdr = &self.workspace.herdr_server;
                    let herdr_updating = matches!(
                        self.workspace.herdr_update_state,
                        crate::workspace::herdr_bridge::HerdrUpdateState::Updating
                    );
                    let herdr_subtitle = match &self.workspace.herdr_update_state {
                        crate::workspace::herdr_bridge::HerdrUpdateState::Updating => {
                            crate::i18n::tr("正在热更新 Herdr Core（运行中的后台终端不受影响）…").to_string()
                        }
                        crate::workspace::herdr_bridge::HerdrUpdateState::Done(msg) => msg.clone(),
                        crate::workspace::herdr_bridge::HerdrUpdateState::Error(err) => err.clone(),
                        crate::workspace::herdr_bridge::HerdrUpdateState::Idle => {
                            if !herdr.installed {
                                crate::i18n::tr("未检测到 herdr-core（安装后即可开启按需多智能体编排）").into()
                            } else {
                                let ver = herdr
                                    .version
                                    .as_deref()
                                    .map(|v| format!("v{}", v.trim_start_matches('v')))
                                    .unwrap_or_else(|| crate::i18n::tr("已安装").into());
                                if herdr.running {
                                    let count = herdr.live_count;
                                    match locale {
                                        crate::i18n::Locale::En => format!(
                                            "{ver} · Running ({count} live sessions) · Hot updates keep sessions alive"
                                        ),
                                        crate::i18n::Locale::ZhTw => format!(
                                            "{ver} · 執行中（{count} 個活躍終端機）· 熱更新不中斷工作階段"
                                        ),
                                        crate::i18n::Locale::Ja => format!(
                                            "{ver} · 稼働中（{count} セッション）· ホットアップデートは維持"
                                        ),
                                        crate::i18n::Locale::ZhCn => format!(
                                            "{ver} · 运行中（{count} 个活跃终端）· 热更新不中断会话"
                                        ),
                                    }
                                } else {
                                    match locale {
                                        crate::i18n::Locale::En => format!("{ver} · Idle (auto-starts on demand)"),
                                        crate::i18n::Locale::ZhTw => format!("{ver} · 未啟動（啟動編排專案時按需自動拉起）"),
                                        crate::i18n::Locale::Ja => format!("{ver} · 待機中（連携プロジェクト起動時に自動開始）"),
                                        crate::i18n::Locale::ZhCn => format!("{ver} · 未启动（启动编排项目时按需自动拉起）"),
                                    }
                                }
                            }
                        }
                    };
                    let herdr_installed = herdr.installed;
                    div()
                        .flex()
                        .flex_col()
                        .child(settings_row(
                            "自动更新检测",
                            &status_text,
                            button(
                                "settings-check-update",
                                btn_label,
                                if open_modal {
                                    ButtonStyle::Primary
                                } else {
                                    ButtonStyle::Secondary
                                },
                                t,
                            )
                            .h(px(30.))
                            .px(px(12.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if open_modal {
                                    this.open_modal_with_focus(Modal::Update, cx);
                                    this.sync_theme(cx);
                                } else {
                                    this.check_for_updates(true, cx);
                                }
                            })),
                            true,
                            t,
                        ))
                        .child(settings_row(
                            "Herdr Core 引擎",
                            &herdr_subtitle,
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .when(herdr_installed, |s| {
                                    s.child(
                                        icon_button(
                                            "settings-refresh-herdr",
                                            Icon::RotateCw,
                                            "刷新 Herdr Core 状态",
                                            t,
                                        )
                                        .w(px(30.))
                                        .h(px(30.))
                                        .rounded(px(7.))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.refresh_herdr(cx);
                                            this.message(Ok("已刷新 Herdr Core 状态".into()), cx);
                                        })),
                                    )
                                    .child(
                                        button(
                                            "settings-update-herdr",
                                            if herdr_updating {
                                                "更新中…"
                                            } else {
                                                "更新 Herdr Core"
                                            },
                                            ButtonStyle::Secondary,
                                            t,
                                        )
                                        .h(px(30.))
                                        .px(px(12.))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.update_herdr_core_action(cx);
                                        })),
                                    )
                                })
                                .when(!herdr_installed, |s| {
                                    s.child(
                                        button(
                                            "settings-redetect-herdr",
                                            "重新检测",
                                            ButtonStyle::Secondary,
                                            t,
                                        )
                                        .h(px(30.))
                                        .px(px(12.))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.redetect_herdr(cx);
                                        })),
                                    )
                                }),
                            false,
                            t,
                        ))
                },
                t,
            ))
            .into_any_element()
    }

    pub fn pick_wallpaper_image(&mut self, cx: &mut Context<Self>) {
        let bg_dir = self.state.paths.backgrounds_dir();
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::i18n::tr("选择终端背景壁纸（PNG / JPG / WebP / GIF）").into()),
        });
        cx.spawn(async move |this, cx| match response.await {
            Ok(Ok(Some(paths))) => {
                if let Some(src) = paths.into_iter().next() {
                    let ext = src
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_lowercase())
                        .unwrap_or_default();
                    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp") {
                        let _ = this.update(cx, |this, cx| {
                            this.message(
                                Err("不支持的图片格式，请选择 PNG / JPG / WebP / GIF".into()),
                                cx,
                            );
                        });
                        return;
                    }
                    let copy_worker = cx.background_executor().spawn(async move {
                        const MAX_WALLPAPER_BYTES: u64 = 20 * 1024 * 1024;
                        const MAX_WALLPAPER_PIXELS: u64 = 25_000_000;
                        let meta = std::fs::metadata(&src).map_err(|e| e.to_string())?;
                        if meta.len() > MAX_WALLPAPER_BYTES {
                            return Err("壁纸图片体积超过 20 MB，请选择更小的图片".to_string());
                        }
                        let (w, h) = image::ImageReader::open(&src)
                            .map_err(|e| e.to_string())?
                            .with_guessed_format()
                            .map_err(|e| e.to_string())?
                            .into_dimensions()
                            .map_err(|e| e.to_string())?;
                        if w == 0 || h == 0 || (w as u64).saturating_mul(h as u64) > MAX_WALLPAPER_PIXELS {
                            return Err("壁纸图片分辨率超过 2500 万像素上限".to_string());
                        }
                        std::fs::create_dir_all(&bg_dir).map_err(|e| e.to_string())?;
                        let stem = src
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("wallpaper")
                            .chars()
                            .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
                            .take(36)
                            .collect::<String>();
                        let clean_stem = if stem.is_empty() {
                            "wallpaper".to_string()
                        } else {
                            stem
                        };
                        let stamp = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis())
                            .unwrap_or(0);
                        let filename = format!("{clean_stem}-{stamp}.{ext}");
                        let dst = bg_dir.join(&filename);
                        std::fs::copy(&src, &dst).map_err(|e| e.to_string())?;
                        Ok(filename)
                    });
                    let copy_res = copy_worker.await;
                    let _ = this.update(cx, |this, cx| match copy_res {
                        Ok(filename) => {
                            if let Some(Modal::Settings(form)) = &mut this.modal {
                                form.draft_wallpapers.push(filename.clone());
                                form.settings.bg_image_path = filename;
                                form.settings.bg_enabled = true;
                            } else {
                                // Modal already closed while copying; remove orphan preview file.
                                let _ = std::fs::remove_file(
                                    this.state.paths.backgrounds_dir().join(&filename),
                                );
                                return;
                            }
                            this.sync_theme(cx);
                            this.message(Ok("壁纸已加载并实时预览".into()), cx);
                        }
                        Err(e) => this.message(Err(format!("壁纸读取失败：{e}")), cx),
                    });
                }
            }
            Ok(Err(e)) => {
                let _ = this.update(cx, |this, cx| this.message(Err(e.to_string()), cx));
            }
            Err(e) => {
                let _ = this.update(cx, |this, cx| this.message(Err(e.to_string()), cx));
            }
            _ => {}
        })
        .detach();
    }

    pub fn save_settings_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Settings(f)) = &mut self.modal else {
            return;
        };
        let settings = f.settings.clone();
        let result = self.state.save_settings(settings.clone());
        if result.is_ok() {
            if let Some(Modal::Settings(f)) = &mut self.modal {
                f.draft_wallpapers.clear();
            }
            let bg_dir = self.state.paths.backgrounds_dir();
            let keep = settings.bg_image_path.clone();
            cx.background_executor()
                .spawn(async move {
                    if let Ok(entries) = std::fs::read_dir(&bg_dir) {
                        for entry in entries.flatten() {
                            let p = entry.path();
                            let keep_this = !keep.is_empty()
                                && p.file_name().and_then(|n| n.to_str()) == Some(keep.as_str());
                            if p.is_file() && !keep_this {
                                let _ = std::fs::remove_file(p);
                            }
                        }
                    }
                })
                .detach();
            self.sync_hook_server_state(cx);
            self.close_modal(window, cx);
            self.message(Ok("设置已保存".into()), cx);
        }
        self.changed(result, cx);
    }

    pub fn pick_backup_json(&mut self, cx: &mut Context<Self>) {
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择 JSON 备份文件".into()),
        });
        cx.spawn(async move |this, cx| match response.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |this, cx| {
                        this.modal = Some(Modal::Restore(path));
                        this.notice = None;
                        this.form_subscriptions.clear();
                        this.sync_theme(cx);
                        cx.notify();
                    });
                }
            }
            Ok(Err(e)) => {
                let _ = this.update(cx, |this, cx| this.message(Err(e.to_string()), cx));
            }
            Err(e) => {
                let _ = this.update(cx, |this, cx| this.message(Err(e.to_string()), cx));
            }
            _ => {}
        })
        .detach();
    }

    pub fn export_backup(&mut self, cx: &mut Context<Self>) {
        let response =
            cx.prompt_for_new_path(&self.state.paths.data_dir, Some("clideck-backup.json"));
        cx.spawn(async move |this, cx| match response.await {
            Ok(Ok(Some(path))) => {
                let _ = this.update(cx, |this, cx| {
                    this.database_job(
                        move |db| {
                            db.export_json_to_file(&path).map_err(|e| e.to_string())?;
                            Ok(format!("备份已导出至 {}", path.display()))
                        },
                        cx,
                    )
                });
            }
            Ok(Err(e)) => {
                let _ = this.update(cx, |this, cx| this.message(Err(e.to_string()), cx));
            }
            Err(e) => {
                let _ = this.update(cx, |this, cx| this.message(Err(e.to_string()), cx));
            }
            _ => {}
        })
        .detach();
    }
}

fn build_font_options(
    current: &str,
    recommended: &[(&str, &str)],
    installed: &[String],
) -> Vec<(String, String)> {
    let mut options: Vec<(String, String)> = Vec::new();
    let has = |name: &str| {
        installed
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(name))
    };
    let mut push_unique = |value: String, label: String| {
        if !options
            .iter()
            .any(|(existing, _)| existing.eq_ignore_ascii_case(&value))
        {
            options.push((value, label));
        }
    };
    for &(family, label) in recommended {
        if installed.is_empty() || has(family) || current.eq_ignore_ascii_case(family) {
            push_unique(family.to_owned(), label.to_owned());
        }
    }
    if !current.trim().is_empty() {
        push_unique(current.to_owned(), format!("{current}（当前）"));
    }
    for font_name in installed {
        if font_name.starts_with('.') || font_name.starts_with('@') {
            continue;
        }
        push_unique(font_name.clone(), font_name.clone());
    }
    options
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_preview_edits_only_the_draft_and_keeps_all_other_settings() {
        let saved = AppSettings::default();
        let mut draft = saved.clone();
        select_palette(&mut draft, "warm-paper");
        assert_eq!(draft.theme, "light");
        assert_eq!(draft.palette, "warm-paper");
        assert_eq!(saved, AppSettings::default());
        switch_theme_mode(&mut draft, false);
        assert_eq!(draft.theme, "dark");
        assert_eq!(draft.palette, "terminal-emerald");
        select_palette(&mut draft, "dracula-purple");
        assert_eq!(draft.theme, "dark");
    }

    #[test]
    fn font_options_prioritize_recommended_installed_fonts_and_deduplicate() {
        let installed = vec![
            ".SystemUIFont".into(),
            "@SimSun".into(),
            "Arial".into(),
            "Cascadia Mono".into(),
            "Consolas".into(),
        ];
        let options = build_font_options(
            "Consolas",
            &[
                ("Cascadia Mono", "Cascadia Mono（推荐）"),
                ("JetBrains Mono", "JetBrains Mono"),
                ("Consolas", "Consolas（系统自带）"),
            ],
            &installed,
        );
        assert_eq!(options[0].0, "Cascadia Mono");
        assert_eq!(options[1].0, "Consolas");
        assert_eq!(options[2].0, "Arial");
        assert!(!options.iter().any(|(v, _)| v.starts_with('.') || v.starts_with('@')));
    }
}
