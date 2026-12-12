use super::{
    AppView,
    icons::{Icon, clideck_logo, icon},
};
use gpui::{AnyElement, Context, FontWeight, Window, WindowControlArea, div, prelude::*, px};

impl AppView {
    /// Quiet, seamless top titlebar inspired by upstream CLI-Manager:
    /// crisp CliDeck icon + title on left, spacious drag region, native Win11 controls on right.
    pub fn render_titlebar(&self, window: &mut Window, _cx: &mut Context<Self>) -> AnyElement {
        let t = self.t();
        let restore = window.is_maximized();
        div()
            .id("titlebar")
            .w_full()
            .h(px(34.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .bg(t.titlebar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .pl(px(12.))
                    .gap(px(8.))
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
            .child(
                div().h_full().flex().items_center().flex_shrink_0().children(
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
                                        .child(icon(mark, 11.5, gpui::rgb(0xffffff).into())),
                                )
                            })
                    }),
                ),
            )
            .into_any_element()
    }
}
