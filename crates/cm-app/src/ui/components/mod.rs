pub(crate) mod text_input;

use super::{
    icons::{Icon, icon},
    theme::Theme,
};
use gpui::{Div, SharedString, Stateful, div, prelude::*, px};

#[derive(Clone, Copy)]
pub(crate) enum ButtonStyle {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

pub(crate) fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    style: ButtonStyle,
    t: Theme,
) -> Stateful<Div> {
    let (background, foreground) = match style {
        ButtonStyle::Primary => (t.accent, t.accent_fg),
        ButtonStyle::Secondary => (t.surface, t.text),
        ButtonStyle::Ghost => (gpui::transparent_black(), t.muted),
        ButtonStyle::Danger => (gpui::transparent_black(), t.danger),
    };
    let label: SharedString = label.into();
    let has_label = !label.is_empty();
    let mut el = div()
        .id(id.into())
        .flex()
        .items_center()
        .justify_center()
        .h(px(32.))
        .px(px(11.))
        .when(has_label, |s| s.gap(px(6.)))
        .rounded(px(7.))
        .border_1()
        .border_color(if matches!(style, ButtonStyle::Secondary) {
            t.border
        } else {
            gpui::transparent_black()
        })
        .bg(background)
        .text_color(foreground)
        .text_size(px(12.))
        .cursor_pointer()
        .tab_stop(true)
        .focus(move |s| s.border_1().border_color(t.accent))
        .hover(move |s| match style {
            ButtonStyle::Primary => s.bg(t.accent_hover).text_color(t.accent_fg),
            ButtonStyle::Danger => s.bg(t.danger_soft).text_color(t.danger),
            _ => s.bg(t.surface_hover).text_color(t.text),
        })
        .active(move |s| s.bg(t.selected));
    if has_label {
        el = el.child(label);
    }
    el
}

pub(crate) fn icon_button(
    id: impl Into<SharedString>,
    mark: Icon,
    tip: &'static str,
    t: Theme,
) -> Stateful<Div> {
    button(id, "", ButtonStyle::Ghost, t)
        .w(px(26.))
        .h(px(26.))
        .flex_shrink_0()
        .px(px(0.))
        .gap(px(0.))
        .child(icon(mark, 14., t.muted))
        .tooltip(move |_, cx| cx.new(|_| Tip(tip, t)).into())
}

pub(crate) fn kbd(label: impl Into<SharedString>, t: Theme) -> Div {
    div()
        .flex_shrink_0()
        .h(px(19.))
        .px(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .border_1()
        .border_color(t.border)
        .bg(t.pane_header)
        .text_size(px(10.))
        .text_color(t.muted)
        .child(label.into())
}

pub(crate) fn toggle_switch(
    id: impl Into<SharedString>,
    label: &str,
    enabled: bool,
    t: Theme,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .w_full()
        .h(px(30.))
        .flex()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .tab_stop(true)
        .rounded(px(6.))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(t.text_secondary)
                .child(label.to_owned()),
        )
        .child(switch_knob(enabled, t))
}

pub(crate) fn switch_knob(enabled: bool, t: Theme) -> Div {
    div()
        .w(px(34.))
        .h(px(19.))
        .p(px(2.))
        .flex()
        .items_center()
        .rounded_full()
        .flex_shrink_0()
        .bg(if enabled { t.accent } else { t.border_strong })
        .when(enabled, |s| s.justify_end())
        .child(
            div()
                .w(px(15.))
                .h(px(15.))
                .rounded_full()
                .bg(gpui::rgb(0xffffff)),
        )
}

struct Tip(&'static str, Theme);
impl gpui::Render for Tip {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .px(px(9.))
            .py(px(5.))
            .rounded(px(6.))
            .bg(self.1.surface)
            .border_1()
            .border_color(self.1.border_strong)
            .text_color(self.1.text)
            .text_size(px(11.))
            .child(self.0)
    }
}

pub(crate) fn field(label: &str, element: impl IntoElement, t: Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(5.))
        .w_full()
        .child(
            div()
                .text_size(px(11.5))
                .text_color(t.muted)
                .child(label.to_owned()),
        )
        .child(element)
}

pub(crate) fn select(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    t: Theme,
) -> Stateful<Div> {
    button(id, "", ButtonStyle::Secondary, t)
        .w_full()
        .justify_between()
        .border_1()
        .border_color(t.border)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_left()
                .overflow_hidden()
                .whitespace_nowrap()
                .child(label.into()),
        )
        .child(icon(Icon::ChevronDown, 12., t.muted))
}
