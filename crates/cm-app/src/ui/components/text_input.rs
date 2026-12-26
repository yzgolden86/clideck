//! Small native GPUI editor. Byte offsets are private; the platform contract uses UTF-16.
use crate::ui::theme::Theme;
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, LayoutId, MouseButton, PaintQuad,
    Pixels, Point, ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle,
    Window, actions, div, fill, point, prelude::*, px, relative, size,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

actions!(
    text_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        InsertNewline,
        Paste,
        Cut,
        Copy
    ]
);

pub(crate) fn bind_keys(cx: &mut App) {
    use gpui::KeyBinding;
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some("TextInput")),
        KeyBinding::new("delete", Delete, Some("TextInput")),
        KeyBinding::new("left", Left, Some("TextInput")),
        KeyBinding::new("right", Right, Some("TextInput")),
        KeyBinding::new("shift-left", SelectLeft, Some("TextInput")),
        KeyBinding::new("shift-right", SelectRight, Some("TextInput")),
        KeyBinding::new("ctrl-a", SelectAll, Some("TextInput")),
        KeyBinding::new("ctrl-v", Paste, Some("TextInput")),
        KeyBinding::new("ctrl-c", Copy, Some("TextInput")),
        KeyBinding::new("ctrl-x", Cut, Some("TextInput")),
        KeyBinding::new("home", Home, Some("TextInput")),
        KeyBinding::new("end", End, Some("TextInput")),
        KeyBinding::new("enter", InsertNewline, Some("MultilineTextInput")),
        KeyBinding::new("up", Up, Some("MultilineTextInput")),
        KeyBinding::new("down", Down, Some("MultilineTextInput")),
    ]);
}

#[derive(Default)]
pub(crate) struct Editor {
    pub text: String,
    selection: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
}

fn clamp_char_boundary(text: &str, byte: usize) -> usize {
    let mut idx = byte.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

impl Editor {
    fn cursor(&self) -> usize {
        if self.reversed {
            self.selection.start
        } else {
            self.selection.end
        }
    }
    fn from_utf16(text: &str, offset: usize) -> usize {
        let mut count = 0;
        for (byte, ch) in text.char_indices() {
            if count >= offset {
                return byte;
            }
            // Clamp malformed offsets inside surrogate pairs to the start of the scalar.
            if count + ch.len_utf16() > offset {
                return byte;
            }
            count += ch.len_utf16();
        }
        text.len()
    }
    fn to_utf16(&self, byte: usize) -> usize {
        let safe = clamp_char_boundary(&self.text, byte);
        self.text[..safe].encode_utf16().count()
    }
    fn utf16_range(&self, range: &Range<usize>) -> Range<usize> {
        self.to_utf16(range.start)..self.to_utf16(range.end)
    }
    fn byte_range(&self, range: Range<usize>) -> Range<usize> {
        let start = Self::from_utf16(&self.text, range.start);
        start..Self::from_utf16(&self.text, range.end).max(start)
    }
    fn move_to(&mut self, offset: usize, extend: bool) {
        let offset = clamp_char_boundary(&self.text, offset);
        let anchor = if extend {
            if self.reversed {
                self.selection.end
            } else {
                self.selection.start
            }
        } else {
            offset
        };
        self.selection = anchor.min(offset)..anchor.max(offset);
        self.reversed = offset < anchor;
    }
    fn move_vertical(&mut self, delta: isize) {
        let cursor = clamp_char_boundary(&self.text, self.cursor());
        let mut lines: Vec<(usize, usize)> = Vec::new();
        let mut start = 0usize;
        for raw in self.text.split_inclusive('\n') {
            let len = raw.strip_suffix('\n').unwrap_or(raw).len();
            lines.push((start, len));
            start += raw.len();
        }
        if lines.is_empty() || self.text.ends_with('\n') {
            lines.push((self.text.len(), 0));
        }
        let current_row = lines
            .iter()
            .position(|&(s, len)| cursor >= s && cursor <= s + len)
            .unwrap_or(lines.len() - 1);
        let target_row = if delta < 0 {
            current_row.saturating_sub(delta.unsigned_abs())
        } else {
            (current_row + delta as usize).min(lines.len() - 1)
        };
        if target_row == current_row {
            return;
        }
        let (cur_start, _) = lines[current_row];
        let col_graphemes = self.text[cur_start..cursor].graphemes(true).count();
        let (dst_start, dst_len) = lines[target_row];
        let dst_slice = &self.text[dst_start..dst_start + dst_len];
        let dst_offset = dst_slice
            .grapheme_indices(true)
            .nth(col_graphemes)
            .map(|(idx, _)| dst_start + idx)
            .unwrap_or(dst_start + dst_len);
        self.move_to(dst_offset, false);
    }
    fn previous(&self) -> usize {
        self.text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .rev()
            .find(|&i| i < self.cursor())
            .unwrap_or(0)
    }
    fn next(&self) -> usize {
        self.text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .find(|&i| i > self.cursor())
            .unwrap_or(self.text.len())
    }
    fn replace(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        mark: bool,
        selected: Option<Range<usize>>,
    ) {
        let range = range
            .map(|r| self.byte_range(r))
            .or(self.marked.clone())
            .unwrap_or(self.selection.clone());
        self.text.replace_range(range.clone(), text);
        self.marked = (mark && !text.is_empty()).then_some(range.start..range.start + text.len());
        self.selection = if let Some(selected) = selected {
            let start = Self::from_utf16(text, selected.start);
            let end = Self::from_utf16(text, selected.end).max(start);
            range.start + start..range.start + end
        } else {
            range.start + text.len()..range.start + text.len()
        };
        self.reversed = false;
    }
}

pub(crate) struct TextInput {
    pub editor: Editor,
    pub focus: FocusHandle,
    placeholder: SharedString,
    pub theme: Theme,
    multiline: bool,
    multiline_height: f32,
    borderless: bool,
    layouts: Vec<(ShapedLine, usize, usize, usize)>,
    bounds: Option<Bounds<Pixels>>,
    scroll_x: Pixels,
    scroll_y: usize,
    selecting: bool,
}

impl TextInput {
    pub fn new(value: &str, placeholder: &str, t: Theme, cx: &mut Context<Self>) -> Self {
        Self {
            editor: Editor {
                text: value.into(),
                selection: value.len()..value.len(),
                ..Default::default()
            },
            focus: cx.focus_handle().tab_stop(true),
            placeholder: placeholder.to_owned().into(),
            theme: t,
            multiline: false,
            multiline_height: 90.,
            borderless: false,
            layouts: Vec::new(),
            bounds: None,
            scroll_x: px(0.),
            scroll_y: 0,
            selecting: false,
        }
    }
    pub fn new_multiline(value: &str, placeholder: &str, t: Theme, cx: &mut Context<Self>) -> Self {
        let mut input = Self::new(value, placeholder, t, cx);
        input.multiline = true;
        input
    }
    pub fn new_multiline_with_height(
        value: &str,
        placeholder: &str,
        height: f32,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = Self::new_multiline(value, placeholder, t, cx);
        input.multiline_height = height.max(90.);
        input
    }
    pub fn new_borderless(
        value: &str,
        placeholder: &str,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = Self::new(value, placeholder, t, cx);
        input.borderless = true;
        input
    }
    pub fn value(&self) -> &str {
        &self.editor.text
    }
    pub fn composing(&self) -> bool {
        self.editor.marked.is_some()
    }
    pub fn set(&mut self, value: &str, cx: &mut Context<Self>) {
        self.editor = Editor {
            text: value.into(),
            selection: value.len()..value.len(),
            ..Default::default()
        };
        self.layouts.clear();
        self.scroll_x = px(0.);
        self.scroll_y = 0;
        cx.notify();
    }
    fn mouse_index(&self, pos: Point<Pixels>) -> usize {
        let Some(bounds) = self.bounds else {
            return 0;
        };
        if self.editor.text.is_empty() {
            return 0;
        }
        let row = (f32::from(pos.y - bounds.top()) / 18.).floor().max(0.) as usize + self.scroll_y;
        let Some((line, start, len, _)) = self
            .layouts
            .get(row.min(self.layouts.len().saturating_sub(1)))
        else {
            return 0;
        };
        let raw = (*start + line.closest_index_for_x(pos.x - bounds.left() + self.scroll_x))
            .min(*start + *len)
            .min(self.editor.text.len());
        clamp_char_boundary(&self.editor.text, raw)
    }
    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        let pos = if self.editor.selection.is_empty() {
            self.editor.previous()
        } else {
            self.editor.selection.start
        };
        self.editor.move_to(pos, false);
        cx.notify();
    }
    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        let pos = if self.editor.selection.is_empty() {
            self.editor.next()
        } else {
            self.editor.selection.end
        };
        self.editor.move_to(pos, false);
        cx.notify();
    }
    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_to(self.editor.previous(), true);
        cx.notify();
    }
    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_to(self.editor.next(), true);
        cx.notify();
    }
    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_to(0, false);
        self.editor.move_to(self.editor.text.len(), true);
        cx.notify();
    }
    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_to(0, false);
        cx.notify();
    }
    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.move_to(self.editor.text.len(), false);
        cx.notify();
    }
    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.selection.is_empty() {
            self.editor.move_to(self.editor.previous(), true);
        }
        self.replace_text_in_range(None, "", window, cx);
    }
    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.selection.is_empty() {
            self.editor.move_to(self.editor.next(), true);
        }
        self.replace_text_in_range(None, "", window, cx);
    }
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text, window, cx);
        }
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.selection.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.editor.text[self.editor.selection.clone()].into(),
            ));
        }
    }
    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(&Copy, window, cx);
        if !self.editor.selection.is_empty() {
            self.replace_text_in_range(None, "", window, cx);
        }
    }
    fn insert_newline(&mut self, _: &InsertNewline, _: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            self.editor.replace(None, "\n", false, None);
            self.layouts.clear();
            cx.notify();
        }
    }
    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            self.editor.move_vertical(-1);
            cx.notify();
        }
    }
    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            self.editor.move_vertical(1);
            cx.notify();
        }
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.editor.byte_range(range);
        *actual = Some(self.editor.utf16_range(&range));
        Some(self.editor.text[range].into())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.editor.utf16_range(&self.editor.selection),
            reversed: self.editor.reversed,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.editor
            .marked
            .as_ref()
            .map(|r| self.editor.utf16_range(r))
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.marked = None;
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = if self.multiline {
            text.replace('\r', "")
        } else {
            text.replace(['\r', '\n'], " ")
        };
        self.editor.replace(range, &text, false, None);
        self.layouts.clear();
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.replace(range, text, true, selected);
        self.layouts.clear();
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let bounds = self.bounds?;
        if self.layouts.is_empty() {
            return Some(Bounds::new(bounds.origin, size(px(2.), px(18.))));
        }
        let range = self.editor.byte_range(range);
        let (line_start, line_end) = self
            .layouts
            .iter()
            .find(|(_, start, len, _)| range.start >= *start && range.start <= *start + *len)
            .or_else(|| self.layouts.last())
            .map(|(line, start, len, row_idx)| {
                let start_in_line = clamp_char_boundary(
                    line.text.as_ref(),
                    range.start.saturating_sub(*start).min(line.text.len()),
                );
                let begin = line.x_for_index(start_in_line);
                let end = if range.end <= *start + *len {
                    let end_in_line = clamp_char_boundary(
                        line.text.as_ref(),
                        range.end.saturating_sub(*start).min(line.text.len()),
                    );
                    line.x_for_index(end_in_line)
                } else {
                    begin
                };
                let rel_row = (*row_idx as f32) - (self.scroll_y as f32);
                (
                    point(begin, bounds.top() + px(18.) * rel_row),
                    point(end, bounds.top() + px(18.) * (rel_row + 1.)),
                )
            })?;
        Some(Bounds::from_corners(
            point(bounds.left() + line_start.x - self.scroll_x, line_start.y),
            point(bounds.left() + line_end.x - self.scroll_x, line_end.y),
        ))
    }
    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.editor.to_utf16(self.mouse_index(point)))
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

struct InputElement {
    input: Entity<TextInput>,
}
struct PaintState {
    lines: Vec<(ShapedLine, usize, usize, usize)>,
    cursor: Option<PaintQuad>,
    selections: Vec<PaintQuad>,
    scroll_x: Pixels,
    scroll_y: usize,
    visible: usize,
}
impl IntoElement for InputElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for InputElement {
    type RequestLayoutState = ();
    type PrepaintState = PaintState;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let input = self.input.read(cx);
        style.size.height = px(if input.multiline {
            (input.multiline_height - 12.).max(78.)
        } else {
            22.
        })
        .into();
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> PaintState {
        let input = self.input.read(cx);
        let editor = &input.editor;
        let style = window.text_style();
        let empty = editor.text.is_empty();
        let text = if empty {
            crate::i18n::tr_cow(input.placeholder.as_ref()).into_owned()
        } else {
            editor.text.clone()
        };
        let row_height = px(18.);
        let mut lines = Vec::new();
        let mut start = 0usize;
        for raw in text.split_inclusive('\n') {
            let value = raw.strip_suffix('\n').unwrap_or(raw);
            let len = value.len();
            let display: SharedString = value.to_owned().into();
            let run = TextRun {
                len: display.len(),
                font: style.font(),
                color: if empty {
                    input.theme.muted
                } else {
                    input.theme.text
                },
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let runs: Vec<TextRun> = if !empty {
                if let Some(marked) = &editor.marked {
                    let a = marked.start.saturating_sub(start).min(len);
                    let b = marked.end.saturating_sub(start).min(len);
                    vec![
                        TextRun {
                            len: a,
                            ..run.clone()
                        },
                        TextRun {
                            len: b.saturating_sub(a),
                            underline: Some(UnderlineStyle {
                                color: Some(input.theme.accent),
                                thickness: px(1.),
                                wavy: false,
                            }),
                            ..run.clone()
                        },
                        TextRun {
                            len: len.saturating_sub(b),
                            ..run
                        },
                    ]
                    .into_iter()
                    .filter(|r| r.len > 0)
                    .collect()
                } else {
                    vec![run]
                }
            } else {
                vec![run]
            };
            let line = window.text_system().shape_line(
                display,
                style.font_size.to_pixels(window.rem_size()),
                &runs,
                None,
            );
            let row_idx = lines.len();
            lines.push((line, start, len, row_idx));
            start += raw.len();
            if !input.multiline {
                break;
            }
            if lines.len() >= 4096 {
                break;
            }
        }
        if lines.is_empty() {
            let display: SharedString = "".into();
            let run = TextRun {
                len: 0,
                font: style.font(),
                color: input.theme.text,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            lines.push((
                window.text_system().shape_line(
                    display,
                    style.font_size.to_pixels(window.rem_size()),
                    &[run],
                    None,
                ),
                0,
                0,
                0,
            ));
        }
        if input.multiline && editor.text.ends_with('\n') {
            let display: SharedString = "".into();
            let run = TextRun {
                len: 0,
                font: style.font(),
                color: input.theme.text,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let row_idx = lines.len();
            lines.push((
                window.text_system().shape_line(
                    display,
                    style.font_size.to_pixels(window.rem_size()),
                    &[run],
                    None,
                ),
                editor.text.len(),
                0,
                row_idx,
            ));
        }
        let cursor_offset = editor.cursor();
        let cursor_index = lines
            .iter()
            .position(|(_, start, len, _)| cursor_offset <= *start + *len)
            .unwrap_or(lines.len() - 1);
        let visible = if input.multiline {
            (f32::from(bounds.size.height / row_height).floor() as usize).max(1)
        } else {
            1
        };
        let max_scroll_y = lines.len().saturating_sub(visible);
        let base_scroll_y = input.scroll_y.min(max_scroll_y);
        let scroll_y = if cursor_index < base_scroll_y {
            cursor_index
        } else if cursor_index >= base_scroll_y + visible {
            (cursor_index + 1 - visible).min(max_scroll_y)
        } else {
            base_scroll_y
        };
        let (cursor_line, cursor_start, _, _) = lines[cursor_index].clone();
        let cursor_x = cursor_line.x_for_index(clamp_char_boundary(
            cursor_line.text.as_ref(),
            cursor_offset
                .saturating_sub(cursor_start)
                .min(cursor_line.text.len()),
        ));
        let scroll_x = if input.multiline {
            px(0.)
        } else {
            px(clamp_horizontal_scroll(
                f32::from(input.scroll_x),
                f32::from(cursor_x),
                f32::from(cursor_line.width),
                f32::from(bounds.size.width),
            ))
        };
        let mut selections = Vec::new();
        if !editor.selection.is_empty() {
            for (index, (line, start, len, _)) in lines
                .iter()
                .enumerate()
                .skip(scroll_y)
                .take(visible + 1)
            {
                let a = editor.selection.start.max(*start).min(*start + *len);
                let b = editor.selection.end.max(*start).min(*start + *len);
                if b > a {
                    let y = bounds.top() + row_height * ((index - scroll_y) as f32);
                    selections.push(fill(
                        Bounds::from_corners(
                            point(bounds.left() - scroll_x + line.x_for_index(a - *start), y),
                            point(
                                bounds.left() - scroll_x + line.x_for_index(b - *start),
                                y + row_height,
                            ),
                        ),
                        input.theme.accent.opacity(0.3),
                    ));
                }
            }
        }
        let cursor = (editor.selection.is_empty()
            && cursor_index >= scroll_y
            && cursor_index < scroll_y + visible)
            .then(|| {
                fill(
                    Bounds::new(
                        point(
                            bounds.left() - scroll_x + cursor_x,
                            bounds.top() + row_height * ((cursor_index - scroll_y) as f32),
                        ),
                        size(px(1.5), row_height),
                    ),
                    input.theme.accent,
                )
            });
        PaintState {
            lines,
            cursor,
            selections,
            scroll_x,
            scroll_y,
            visible,
        }
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        state: &mut PaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.input.read(cx).focus.clone();
        if focus.is_focused(window) {
            window.handle_input(
                &focus,
                ElementInputHandler::new(bounds, self.input.clone()),
                cx,
            );
        }
        for quad in state.selections.drain(..) {
            window.paint_quad(quad);
        }
        for (index, (line, _, _, _)) in state
            .lines
            .iter()
            .enumerate()
            .skip(state.scroll_y)
            .take(state.visible + 1)
        {
            let _ = line.paint(
                point(
                    bounds.left() - state.scroll_x,
                    bounds.top() + px(18.) * ((index - state.scroll_y) as f32),
                ),
                px(18.),
                window,
                cx,
            );
        }
        if focus.is_focused(window) {
            if let Some(quad) = state.cursor.take() {
                window.paint_quad(quad);
            }
        }
        self.input.update(cx, |input, _| {
            input.layouts = state.lines.clone();
            input.bounds = Some(bounds);
            input.scroll_x = state.scroll_x;
            input.scroll_y = state.scroll_y;
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        div()
            .id("input")
            .key_context(if self.multiline {
                "TextInput MultilineTextInput"
            } else {
                "TextInput"
            })
            .track_focus(&self.focus)
            .w_full()
            .min_w_0()
            .h(px(if self.multiline {
                self.multiline_height
            } else if self.borderless {
                26.
            } else {
                34.
            }))
            .flex()
            .when(self.multiline, |s| s.items_start())
            .when(!self.multiline, |s| s.items_center())
            .when(self.borderless, |s| s.bg(gpui::transparent_black()))
            .when(!self.borderless, |s| {
                s.px(px(9.))
                    .py(px(5.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.input_bg)
                    .focus(|s| s.border_color(t.accent))
            })
            .cursor(CursorStyle::IBeam)
            .overflow_hidden()
            .text_size(px(12.))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::insert_newline))
            .when(self.multiline, |s| {
                s.on_scroll_wheel(cx.listener(|this, event: &gpui::ScrollWheelEvent, _, cx| {
                    let delta = f32::from(event.delta.pixel_delta(px(18.)).y);
                    let visible = this
                        .bounds
                        .map(|b| (f32::from(b.size.height) / 18.).floor().max(1.) as usize)
                        .unwrap_or(4);
                    let max_scroll = this.layouts.len().saturating_sub(visible);
                    if delta < 0.0 {
                        this.scroll_y = (this.scroll_y + 1).min(max_scroll);
                    } else if delta > 0.0 {
                        this.scroll_y = this.scroll_y.saturating_sub(1);
                    }
                    cx.notify();
                }))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    window.focus(&this.focus);
                    this.selecting = true;
                    if event.click_count == 2 {
                        this.select_all(&SelectAll, window, cx);
                    } else {
                        this.editor
                            .move_to(this.mouse_index(event.position), event.modifiers.shift);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if this.selecting {
                    this.editor.move_to(this.mouse_index(event.position), true);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.selecting = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.selecting = false),
            )
            .child(InputElement { input: cx.entity() })
    }
}

fn clamp_horizontal_scroll(
    current_scroll_x: f32,
    cursor_x: f32,
    content_width: f32,
    viewport_width: f32,
) -> f32 {
    if !viewport_width.is_finite() || viewport_width <= 0.0 {
        return 0.0;
    }
    let usable_width = (viewport_width - 4.0).max(0.0);
    let max_scroll = (content_width - usable_width).max(0.0);
    let mut scroll = current_scroll_x.clamp(0.0, max_scroll);
    if cursor_x - scroll > usable_width {
        scroll = (cursor_x - usable_width).max(0.0);
    } else if cursor_x < scroll {
        scroll = cursor_x.max(0.0);
    }
    scroll.clamp(0.0, max_scroll)
}

#[cfg(test)]
mod tests {
    use super::{Editor, clamp_horizontal_scroll};
    #[test]
    fn utf16_offsets_and_invalid_surrogate_offsets_never_split_scalars() {
        let e = Editor {
            text: "a中😀b".into(),
            ..Default::default()
        };
        assert_eq!(e.byte_range(2..4), 4..8);
        assert_eq!(e.byte_range(3..999), 4..9);
        assert_eq!(e.utf16_range(&(4..8)), 2..4);
    }
    #[test]
    fn ime_replaces_composition_at_nonzero_offset_and_commits_once() {
        let mut e = Editor {
            text: "abTAIL".into(),
            selection: 2..2,
            ..Default::default()
        };
        e.replace(None, "ni", true, Some(1..2));
        assert_eq!(e.selection, 3..4);
        e.replace(None, "你😀", true, Some(1..3));
        assert_eq!(e.selection, 5..9);
        e.replace(None, "你好", false, None);
        assert_eq!(e.text, "ab你好TAIL");
        assert_eq!(e.selection, 8..8);
        assert!(e.marked.is_none());
    }
    #[test]
    fn navigation_deletes_whole_graphemes_and_reverses_selection() {
        let mut e = Editor {
            text: "中e\u{301}👨‍👩‍👧‍👦".into(),
            ..Default::default()
        };
        e.move_to(e.text.len(), false);
        let previous = e.previous();
        e.move_to(previous, true);
        e.replace(None, "", false, None);
        assert_eq!(e.text, "中e\u{301}");
        e.move_to(0, true);
        assert!(e.reversed);
        e.replace(None, "完成", false, None);
        assert_eq!(e.text, "完成");
    }
    #[test]
    fn multiline_editor_keeps_line_breaks_and_clamps_empty_final_row() {
        let mut e = Editor {
            text: "TOKEN=dev".into(),
            selection: 9..9,
            ..Default::default()
        };
        e.replace(None, "\nMODE=测试", false, None);
        assert_eq!(e.text, "TOKEN=dev\nMODE=测试");
        let rows: Vec<_> = e.text.split_inclusive('\n').collect();
        assert_eq!(rows, ["TOKEN=dev\n", "MODE=测试"]);
        e.replace(None, "\n", false, None);
        assert!(e.text.ends_with('\n'));
        assert_eq!(e.cursor(), e.text.len());
    }
    #[test]
    fn horizontal_scroll_resets_when_viewport_widens_or_text_fits() {
        // Simulates narrow box scrolling to end, then box expanding back to full width.
        let scrolled_narrow = clamp_horizontal_scroll(0.0, 140.0, 140.0, 24.0);
        assert_eq!(scrolled_narrow, 120.0);
        // Once the input box widens so the whole path fits, scroll_x must snap back to 0.
        assert_eq!(clamp_horizontal_scroll(scrolled_narrow, 140.0, 140.0, 420.0), 0.0);
        // When text is still wider than viewport but shorter than before, pull back to max_scroll.
        assert_eq!(clamp_horizontal_scroll(200.0, 180.0, 180.0, 124.0), 60.0);
        // Moving cursor left reveals earlier characters.
        assert_eq!(clamp_horizontal_scroll(60.0, 25.0, 180.0, 124.0), 25.0);
    }

    #[test]
    fn clamp_char_boundary_and_multiline_vertical_navigation_never_panic_on_cjk() {
        use super::clamp_char_boundary;
        let sample = "你好\n世界";
        assert_eq!(clamp_char_boundary(sample, 1), 0);
        assert_eq!(clamp_char_boundary(sample, 4), 3);
        assert_eq!(clamp_char_boundary(sample, 999), sample.len());

        let mut e = Editor {
            text: "你好世界\n测试\n第三行".into(),
            ..Default::default()
        };
        e.move_to(e.text.len(), false);
        e.move_vertical(-1);
        assert_eq!(e.cursor(), "你好世界\n测试".len());
        e.move_vertical(-1);
        assert_eq!(e.cursor(), "你好".len());
        e.move_vertical(2);
        assert_eq!(e.cursor(), "你好世界\n测试\n第三".len());
    }
}
