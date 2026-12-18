use super::{
    AppView,
    components::icon_button,
    icons::{Icon, clideck_logo, icon},
};
use gpui::{
    AnyElement, Context, FontWeight, Window, WindowControlArea, div, linear_color_stop,
    linear_gradient, prelude::*, px,
};

impl AppView {
    /// Refined top titlebar with permanent sidebar toggle, centered Command Palette pill,
    /// generous window-drag flanks, and native Win11 window controls.
    pub fn render_titlebar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.t();
        let restore = window.is_maximized();
        let bar_top = if t.is_dark {
            t.surface.opacity(0.78)
        } else {
            t.surface
        };
        let sidebar_btn = if self.sidebar_hidden {
            icon_button(
                "titlebar-show-sidebar",
                Icon::PanelLeftOpen,
                "展开侧边栏 (Ctrl+B)",
                t,
            )
            .w(px(26.))
            .h(px(26.))
            .rounded(px(6.))
            .on_click(cx.listener(|this, _, _, cx| {
                this.sidebar_hidden = false;
                this.save_workspace_session(cx);
                cx.notify();
            }))
        } else {
            icon_button(
                "titlebar-hide-sidebar",
                Icon::PanelLeftClose,
                "收起侧边栏 (Ctrl+B)",
                t,
            )
            .w(px(26.))
            .h(px(26.))
            .rounded(px(6.))
            .on_click(cx.listener(|this, _, _, cx| {
                this.sidebar_hidden = true;
                this.save_workspace_session(cx);
                cx.notify();
            }))
        };

        div()
            .id("titlebar")
            .w_full()
            .h(px(36.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .bg(linear_gradient(
                180.,
                linear_color_stop(bar_top, 0.),
                linear_color_stop(t.titlebar, 1.),
            ))
            .border_b_1()
            .border_color(t.border_subtle.opacity(0.85))
            // Left brand + permanent global sidebar toggle + spacious drag region
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .pl(px(12.))
                    .gap(px(8.))
                    .child(
                        div()
                            .h_full()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .window_control_area(WindowControlArea::Drag)
                            .child(clideck_logo(19.))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .child("CliDeck"),
                            ),
                    )
                    .child(sidebar_btn)
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .window_control_area(WindowControlArea::Drag),
                    ),
            )
            // Native Win11 controls
            .child(
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .children(
                        [
                            ("window-min", Icon::WinMinimize, WindowControlArea::Min),
                            (
                                "window-max",
                                if restore {
                                    Icon::WinRestore
                                } else {
                                    Icon::WinMaximize
                                },
                                WindowControlArea::Max,
                            ),
                            ("window-close", Icon::WinClose, WindowControlArea::Close),
                        ]
                        .into_iter()
                        .map(|(id, mark, area)| {
                            div()
                                .id(id)
                                .group(id)
                                .w(px(44.))
                                .h_full()
                                .flex_shrink_0()
                                .relative()
                                .flex()
                                .items_center()
                                .justify_center()
                                .window_control_area(area)
                                .hover(move |s| {
                                    s.bg(if area == WindowControlArea::Close {
                                        gpui::rgb(0xe81123).into()
                                    } else {
                                        t.surface_hover
                                    })
                                })
                                .child(icon(mark, 11.5, t.muted))
                                .when(area == WindowControlArea::Close, |s| {
                                    s.child(
                                        div()
                                            .absolute()
                                            .inset_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .window_control_area(WindowControlArea::Close)
                                            .opacity(0.)
                                            .group_hover(id, |s| s.opacity(1.))
                                            .child(icon(
                                                mark,
                                                11.5,
                                                gpui::rgb(0xffffff).into(),
                                            )),
                                    )
                                })
                        }),
                    ),
            )
            .into_any_element()
    }
}
