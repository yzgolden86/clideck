//! Demand-driven DirectWrite terminal canvas. The PTY owns no GUI objects.
use super::{
    OpenEmbeddedTerminal,
    agent_monitor::{AgentStatus, HookPayload, TabAgentTelemetry},
    file_explorer::{ExplorerFileKind, classify_path},
    clipboard_media::{
        self, ClipboardProbe, TerminalShellKind, detect_image_paste_style, detect_shell_kind,
        format_paths_for_terminal, is_image_path,
    },
    grid::*,
};
use crate::ui::{
    components::{ButtonStyle, button, icon_button},
    icons::{Icon, icon},
    theme::{TerminalColors, Theme},
};
use cm_terminal::{
    CellSnapshot, CursorLineInfo, RenderSnapshot, SessionState, TerminalResizeHandle,
    TerminalSession,
};
use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, ElementInputHandler,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, Font, FontFallbacks, FontFeatures,
    Hsla, KeyBinding, Modifiers, MouseButton, Pixels, Point, SharedString, TextRun, UTF16Selection,
    UnderlineStyle, Window, actions, anchored, canvas, deferred, div, fill, font, point,
    prelude::*, px, size,
};
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::Write,
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug)]
pub(super) enum TerminalEvent {
    Changed,
    NeedsAttention,
    Focused,
    Copied,
    LinkOpened(String),
    PreviewFile { path: PathBuf, session_seq: Option<usize> },
    FindText(String),
    BroadcastBytes(Vec<u8>),
    BroadcastText(String),
    Zoom(i8),
    Notice(Result<String, String>),
    Command(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SessionAddedFile {
    pub seq: usize,
    pub path: PathBuf,
    pub is_image: bool,
    pub dimensions: Option<(u32, u32)>,
    pub size_bytes: u64,
    pub time_label: String,
}

fn current_time_label() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let minutes = (seconds / 60) % (24 * 60);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn log_timestamp() -> String {
    let unix_seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    log_timestamp_from_unix_seconds(unix_seconds)
}

fn log_timestamp_from_unix_seconds(unix_seconds: u64) -> String {
    let days = (unix_seconds / 86_400) as i64;
    let day_seconds = unix_seconds % 86_400;
    let shifted_days = days + 719_468;
    let era = if shifted_days >= 0 {
        shifted_days
    } else {
        shifted_days - 146_096
    } / 146_097;
    let day_of_era = shifted_days - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524
        - day_of_era / 146_096)
        / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        day_seconds / 3_600,
        day_seconds / 60 % 60,
        day_seconds % 60
    )
}

fn selection_find_query(text: &str) -> Option<String> {
    text.lines().map(str::trim).find(|line| !line.is_empty()).map(str::to_owned)
}

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = terminal, no_json)]
struct SendKey {
    key: String,
    control: bool,
    alt: bool,
    shift: bool,
}
actions!(terminal, [Copy, Paste, SelectAll, ClearScrollback]);

pub(super) fn bind_keys(cx: &mut App) {
    let mut bindings = Vec::new();
    for key in [
        "enter",
        "tab",
        "backspace",
        "escape",
        "up",
        "down",
        "left",
        "right",
        "home",
        "end",
        "pageup",
        "pagedown",
        "insert",
        "delete",
        "f1",
        "f2",
        "f3",
        "f4",
        "f5",
        "f6",
        "f7",
        "f8",
        "f9",
        "f10",
        "f11",
        "f12",
    ] {
        for (prefix, control, alt, shift) in [
            ("", false, false, false),
            ("shift-", false, false, true),
            ("ctrl-", true, false, false),
            ("ctrl-shift-", true, false, true),
            ("alt-", false, true, false),
        ] {
            // These two shortcuts rotate tabs at workspace scope.
            if (key == "left" || key == "right") && alt {
                continue;
            }
            if key == "tab" && control {
                continue;
            }
            if key == "insert" && ((shift && !control && !alt) || (control && !shift && !alt)) {
                continue;
            }
            bindings.push(KeyBinding::new(
                &format!("{prefix}{key}"),
                SendKey {
                    key: key.into(),
                    control,
                    alt,
                    shift,
                },
                Some("Terminal"),
            ));
        }
    }
    for letter in b'a'..=b'z' {
        if b"pb".contains(&letter) {
            continue;
        }
        let key = (letter as char).to_string();
        bindings.push(KeyBinding::new(
            &format!("ctrl-{key}"),
            SendKey {
                key,
                control: true,
                alt: false,
                shift: false,
            },
            Some("Terminal"),
        ));
    }
    for key in ["space", "[", "]", "_"] {
        bindings.push(KeyBinding::new(
            &format!("ctrl-{key}"),
            SendKey {
                key: key.into(),
                control: true,
                alt: false,
                shift: false,
            },
            Some("Terminal"),
        ));
    }
    bindings.push(KeyBinding::new("ctrl-shift-c", Copy, Some("Terminal")));
    bindings.push(KeyBinding::new("ctrl-insert", Copy, Some("Terminal")));
    bindings.push(KeyBinding::new("ctrl-shift-v", Paste, Some("Terminal")));
    bindings.push(KeyBinding::new("ctrl-shift-a", SelectAll, Some("Terminal")));
    bindings.push(KeyBinding::new(
        "ctrl-shift-k",
        ClearScrollback,
        Some("Terminal"),
    ));
    bindings.push(KeyBinding::new("shift-insert", Paste, Some("Terminal")));
    cx.bind_keys(bindings);
}

#[derive(Default, Debug)]
struct Composition {
    text: String,
    selected: Range<usize>,
}
impl Composition {
    fn byte(text: &str, offset: usize) -> usize {
        let mut utf16 = 0;
        for (byte, ch) in text.char_indices() {
            if utf16 + ch.len_utf16() > offset {
                return byte;
            }
            utf16 += ch.len_utf16();
        }
        text.len()
    }
    fn replace(&mut self, range: Option<Range<usize>>, text: &str, selected: Option<Range<usize>>) {
        let range = range.unwrap_or(0..self.text.encode_utf16().count());
        let start = Self::byte(&self.text, range.start);
        let end = Self::byte(&self.text, range.end).max(start);
        let base = self.text[..start].encode_utf16().count();
        self.text.replace_range(start..end, text);
        let len = text.encode_utf16().count();
        self.selected = selected
            .map(|r| base + r.start.min(len)..base + r.end.min(len))
            .unwrap_or(base + len..base + len);
    }
}

struct ResizeHold {
    snapshot: Arc<RenderSnapshot>,
    snapshot_generation: u64,
    held_non_empty: usize,
    hold_initial_reflow: bool,
    settle_deadline: Instant,
    deadline: Instant,
    entered_blank: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ShapedFrameKey {
    snapshot_ptr: usize,
    snapshot_generation: u64,
    font_family: String,
    font_size_bits: u32,
    cell_w_bits: u32,
    palette_hash: u64,
    composition_text: String,
    composition_text_color: Hsla,
    composition_underline_color: Hsla,
}

struct CachedShapedFrame {
    key: ShapedFrameKey,
    rows: Vec<Vec<(usize, gpui::ShapedLine)>>,
    composition: Option<gpui::ShapedLine>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResizeHoldAction {
    HoldFrozen,
    PassThroughKeepArmed,
    Release,
}

pub(super) struct TerminalView {
    pub focus: FocusHandle,
    pub request: OpenEmbeddedTerminal,
    pub session: Option<TerminalSession>,
    pub title: Option<String>,
    pub state: SessionState,
    pub error: Option<String>,
    pub theme: Theme,
    pub term_colors: TerminalColors,
    pub font_family: String,
    pub font_size: f32,
    pub line_height: f32,
    pub cursor_style: String,
    pub transparent_bg: bool,
    pub copy_on_select: bool,
    pub right_click_action: String,
    pub click_move_cursor: String,
    pub layout_dragging: bool,
    broadcast_available: bool,
    broadcast_active: bool,
    clipboard_dir: PathBuf,
    pub agent: TabAgentTelemetry,
    pub is_active_tab: bool,
    pub added_files: Vec<SessionAddedFile>,
    pub next_file_seq: usize,
    pub search_matches: Vec<(i32, usize, usize)>,
    pub search_index: usize,
    highlight_line: Option<(i32, Instant)>,
    hovered_link: Option<(i32, usize, usize)>,
    composition: Composition,
    bounds: Option<Bounds<Pixels>>,
    cursor_bounds: Option<Bounds<Pixels>>,
    metrics: GridMetrics,
    spawned_size: (u16, u16),
    synced_size: Option<(u16, u16)>,
    pending_resize: Option<(u16, u16)>,
    resize_seq: u64,
    was_layout_dragging: bool,
    cached_snapshot: Option<(u64, Arc<RenderSnapshot>)>,
    last_populated_frame: Option<(Arc<RenderSnapshot>, u64, usize)>,
    blank_flash_hold: Option<(Arc<RenderSnapshot>, u64, Instant)>,
    resize_hold: Option<ResizeHold>,
    last_telemetry_scan: Option<Instant>,
    shaped_frame_cache: Option<CachedShapedFrame>,
    display_offset: usize,
    selecting: Option<(i32, usize)>,
    selection_anchor: Option<(i32, usize)>,
    pending_click_cursor: Option<(i32, usize)>,
    cursor_move_seq: u64,
    menu: Option<Point<Pixels>>,
    wheel_remainder: f32,
    pub frames: u64,
    pub wakeups: u64,
    cancelled: Arc<AtomicBool>,
}
impl EventEmitter<TerminalEvent> for TerminalView {}

impl TerminalView {
    pub(crate) fn paste_raw_text(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        self.paste_raw_text_with_broadcast(text, true, cx)
    }

    pub(crate) fn paste_raw_text_without_broadcast(
        &mut self,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        self.paste_raw_text_with_broadcast(text, false, cx)
    }

    fn paste_raw_text_with_broadcast(
        &mut self,
        text: &str,
        broadcast: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if text.is_empty() {
            return false;
        }
        let Some(session) = &self.session else {
            return false;
        };
        let payload = match session.prepare_paste_text(text) {
            Ok(payload) => payload,
            Err(error) => {
                self.error = Some(error.clone());
                cx.emit(TerminalEvent::Notice(Err(error)));
                return false;
            }
        };
        if broadcast {
            self.write(payload.as_bytes(), cx)
        } else {
            self.write_local(payload.as_bytes(), cx)
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        request: OpenEmbeddedTerminal,
        theme: Theme,
        term_colors: TerminalColors,
        family: String,
        font_size: f32,
        line_height: f32,
        cursor_style: String,
        transparent_bg: bool,
        copy_on_select: bool,
        right_click_action: String,
        click_move_cursor: String,
        clipboard_dir: PathBuf,
        initial_cols: u16,
        initial_rows: u16,
        cx: &mut Context<Self>,
    ) -> Self {
        let spawn_cols = initial_cols.clamp(40, 400);
        let spawn_rows = initial_rows.clamp(12, 160);
        let (sender, receiver) = async_channel::bounded(1);
        let wake = Arc::new(move || {
            let _ = sender.try_send(());
        });
        let spec = request.spec.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancellation = cancelled.clone();
        let fg_rgb = term_colors.fg_rgb;
        let bg_rgb = term_colors.bg_rgb;
        let suppress_initial_replies = request
            .herdr_address
            .is_some()
            .then_some(Duration::from_millis(350))
            .unwrap_or(Duration::ZERO);
        let worker = cx.background_executor().spawn(async move {
            if cancellation.load(Ordering::Acquire) {
                return Err("terminal closed".into());
            }
            let session = TerminalSession::spawn_with_options(
                spec,
                spawn_cols,
                spawn_rows,
                4_000,
                Some(wake),
                suppress_initial_replies,
            )?;
            session.set_theme_colors(fg_rgb, bg_rgb);
            if cancellation.load(Ordering::Acquire) {
                return Err("terminal closed".into());
            }
            Ok(session)
        });
        cx.spawn(async move |this, cx| {
            let session = worker.await;
            let _ = this.update(cx, |this, cx| {
                if this.cancelled.load(Ordering::Acquire) {
                    return;
                }
                match session {
                    Ok(session) => {
                        session.set_theme_colors(this.term_colors.fg_rgb, this.term_colors.bg_rgb);
                        this.pending_resize = None;
                        this.synced_size = None;
                        this.cached_snapshot = None;
                        this.shaped_frame_cache = None;
                        this.state = session.state();
                        this.title = session.title();
                        this.session = Some(session);
                    }
                    Err(error) => {
                        this.error = Some(error);
                        this.state = SessionState::Exited(None);
                    }
                }
                cx.emit(TerminalEvent::Changed);
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while receiver.recv().await.is_ok() {
                cx.background_executor()
                    .timer(Duration::from_millis(12))
                    .await;
                while receiver.try_recv().is_ok() {}
                if this
                    .update(cx, |this, cx| {
                        this.wakeups += 1;
                        this.refresh_agent_telemetry(cx);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        // Lightweight quiet-state settle check (1.5s) so background AI turns smoothly mark Done.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1500))
                    .await;
                let keep_going = this
                    .update(cx, |this, cx| {
                        if this.cancelled.load(Ordering::Acquire) {
                            return false;
                        }
                        if matches!(this.agent.status, AgentStatus::Running)
                            || this.agent.active_subagents() > 0
                        {
                            this.refresh_agent_telemetry(cx);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
        Self {
            focus: cx.focus_handle(),
            request,
            session: None,
            title: None,
            state: SessionState::Running,
            error: None,
            theme,
            term_colors,
            font_family: family,
            font_size,
            line_height,
            cursor_style,
            transparent_bg,
            copy_on_select,
            right_click_action,
            click_move_cursor,
            layout_dragging: false,
            broadcast_available: false,
            broadcast_active: false,
            clipboard_dir,
            agent: TabAgentTelemetry::default(),
            is_active_tab: true,
            added_files: Vec::new(),
            next_file_seq: 1,
            search_matches: Vec::new(),
            search_index: 0,
            highlight_line: None,
            hovered_link: None,
            composition: Composition::default(),
            bounds: None,
            cursor_bounds: None,
            metrics: GridMetrics::new(
                spawn_cols as f32 * 8.,
                spawn_rows as f32 * 18.,
                8.,
                18.,
            ),
            spawned_size: (spawn_cols, spawn_rows),
            synced_size: None,
            pending_resize: None,
            resize_seq: 0,
            was_layout_dragging: false,
            cached_snapshot: None,
            last_populated_frame: None,
            blank_flash_hold: None,
            resize_hold: None,
            last_telemetry_scan: None,
            shaped_frame_cache: None,
            display_offset: 0,
            selecting: None,
            selection_anchor: None,
            pending_click_cursor: None,
            cursor_move_seq: 0,
            menu: None,
            wheel_remainder: 0.,
            frames: 0,
            wakeups: 0,
            cancelled,
        }
    }

    pub fn grid_dimensions(&self) -> (u16, u16) {
        (self.metrics.columns, self.metrics.rows)
    }

    pub fn apply_hook(&mut self, payload: &HookPayload, cx: &mut Context<Self>) {
        let previous_status = self.agent.status;
        let effectively_focused =
            self.is_active_tab && super::agent_monitor::is_app_window_foreground();
        let abs_line = self.session.as_ref().map(|s| s.current_abs_line());
        self.agent.apply_hook(payload, effectively_focused, abs_line);
        if previous_status != self.agent.status
            && matches!(
                self.agent.status,
                AgentStatus::Done | AgentStatus::Attention | AgentStatus::Failed
            )
        {
            cx.emit(TerminalEvent::NeedsAttention);
        }
        cx.emit(TerminalEvent::Changed);
        cx.notify();
    }

    pub fn sync_herdr_status(&mut self, herdr_status: AgentStatus, cx: &mut Context<Self>) -> bool {
        self.agent.herdr_controlled = true;
        if self.agent.hook_controlled {
            return false;
        }
        let previous = self.agent.status;
        let previous_detail = self.agent.status_detail.clone();
        let effectively_focused =
            self.is_active_tab && super::agent_monitor::is_app_window_foreground();
        let next = match herdr_status {
            AgentStatus::Running => {
                self.agent.seen_running = true;
                self.agent.status_detail = Some("Herdr 运行中".into());
                AgentStatus::Running
            }
            AgentStatus::Attention => {
                self.agent.status_detail = Some("Herdr 等待确认".into());
                AgentStatus::Attention
            }
            AgentStatus::Failed => {
                self.agent.seen_running = false;
                self.agent.status_detail = Some("Herdr 执行异常".into());
                AgentStatus::Failed
            }
            AgentStatus::Done => {
                self.agent.seen_running = false;
                if effectively_focused {
                    self.agent.status_detail = None;
                    AgentStatus::Idle
                } else {
                    self.agent.status_detail = Some("本轮已完成".into());
                    AgentStatus::Done
                }
            }
            AgentStatus::Idle => {
                if previous == AgentStatus::Running && self.agent.seen_running && !effectively_focused
                {
                    self.agent.seen_running = false;
                    self.agent.status_detail = Some("本轮已完成".into());
                    AgentStatus::Done
                } else if previous == AgentStatus::Done && !effectively_focused {
                    AgentStatus::Done
                } else {
                    self.agent.status_detail = None;
                    AgentStatus::Idle
                }
            }
        };
        if next != previous {
            self.agent.transition_to(next, Instant::now());
            if matches!(
                next,
                AgentStatus::Done | AgentStatus::Attention | AgentStatus::Failed
            ) {
                cx.emit(TerminalEvent::NeedsAttention);
            }
        }
        if next != previous || self.agent.status_detail != previous_detail {
            cx.emit(TerminalEvent::Changed);
            cx.notify();
            true
        } else {
            false
        }
    }

    pub fn sync_theme_colors(&self) {
        if let Some(session) = &self.session {
            session.set_theme_colors(self.term_colors.fg_rgb, self.term_colors.bg_rgb);
        }
    }

    pub fn set_search_query(&mut self, query: &str, cx: &mut Context<Self>) {
        self.search_matches = self
            .session
            .as_ref()
            .map(|s| s.search_matches(query))
            .unwrap_or_default();
        self.search_index = self.search_matches.len().saturating_sub(1);
        if let (Some(session), Some(&(line, _, _))) =
            (&self.session, self.search_matches.get(self.search_index))
        {
            let _ = session.scroll_to_line(line);
        }
        cx.notify();
    }

    pub fn step_search(&mut self, delta: i32, cx: &mut Context<Self>) {
        if self.search_matches.is_empty() {
            return;
        }
        let len = self.search_matches.len() as i32;
        self.search_index = (self.search_index as i32 + delta).rem_euclid(len) as usize;
        if let (Some(session), Some(&(line, _, _))) =
            (&self.session, self.search_matches.get(self.search_index))
        {
            let _ = session.scroll_to_line(line);
        }
        cx.notify();
    }

    pub fn clear_search(&mut self, cx: &mut Context<Self>) {
        if !self.search_matches.is_empty() {
            self.search_matches.clear();
            self.search_index = 0;
            cx.notify();
        }
    }

    pub fn jump_to_timeline(
        &mut self,
        abs_line: i64,
        needle: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<cm_terminal::TimelineJumpResult> {
        let session = self.session.as_ref()?;
        let res = session.scroll_to_abs_line(abs_line, needle).ok()?;
        self.display_offset = res.display_offset;
        if !res.alternate_screen {
            let until = Instant::now() + Duration::from_millis(1400);
            self.highlight_line = Some((res.target_line, until));
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(1450))
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view
                        .highlight_line
                        .is_some_and(|(_, deadline)| deadline <= Instant::now())
                    {
                        view.highlight_line = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
        Some(res)
    }

    pub fn scroll_to_bottom(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            let _ = session.scroll_to_bottom();
            self.display_offset = 0;
            cx.notify();
        }
    }

    pub fn set_broadcast_state(&mut self, available: bool, active: bool) {
        self.broadcast_available = available;
        self.broadcast_active = available && active;
    }

    pub fn write_broadcast_bytes(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        self.write_local(bytes, cx);
    }

    pub fn write_broadcast_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let payload = self
            .session
            .as_ref()
            .and_then(|s| s.prepare_text_input(text).ok())
            .unwrap_or_else(|| text.to_owned());
        self.write_local(payload.as_bytes(), cx);
    }

    fn write_local(&mut self, bytes: &[u8], cx: &mut Context<Self>) -> bool {
        self.cursor_move_seq = self.cursor_move_seq.wrapping_add(1);
        let is_submit = bytes == b"\r" || bytes == b"\n" || bytes == b"\r\n";
        self.agent.note_user_input(is_submit, Instant::now());
        self.resize_hold = None;
        self.blank_flash_hold = None;
        let mut written = false;
        if let Some(session) = &self.session {
            let _ = session.scroll_to_bottom();
            let _ = session.clear_selection();
            match session.write_bytes(bytes) {
                Ok(()) => written = true,
                Err(error) => self.error = Some(error),
            }
        }
        cx.notify();
        written
    }

    fn write_cursor_navigation(&mut self, bytes: &[u8], cx: &mut Context<Self>) -> bool {
        self.agent.note_user_input(false, Instant::now());
        self.resize_hold = None;
        self.blank_flash_hold = None;
        let mut written = false;
        if let Some(session) = &self.session {
            let _ = session.scroll_to_bottom();
            let _ = session.clear_selection();
            match session.write_bytes(bytes) {
                Ok(()) => written = true,
                Err(error) => self.error = Some(error),
            }
        }
        cx.notify();
        written
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &self.session else {
            return;
        };
        if session.select_all().is_ok() && self.copy_on_select && self.copy(cx) {
            cx.emit(TerminalEvent::Copied);
        }
        cx.notify();
    }

    fn clear_scrollback(&mut self, cx: &mut Context<Self>) {
        self.resize_hold = None;
        self.blank_flash_hold = None;
        self.last_populated_frame = None;
        if let Some(session) = &self.session {
            let _ = session.clear_screen();
            self.display_offset = 0;
            self.selection_anchor = None;
            self.selecting = None;
            self.pending_click_cursor = None;
            self.cursor_move_seq = self.cursor_move_seq.wrapping_add(1);
        }
        cx.notify();
    }

    pub fn export_log(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &self.session else {
            cx.emit(TerminalEvent::Notice(Err(crate::i18n::tr("终端会话不可用").into())));
            return;
        };
        let text = match session.dump_all_text() {
            Ok(text) => text,
            Err(error) => {
                cx.emit(TerminalEvent::Notice(Err(error)));
                return;
            }
        };
        let directory = self
            .request
            .spec
            .cwd
            .as_deref()
            .filter(|cwd| cwd.is_dir())
            .map(Path::to_path_buf)
            .unwrap_or_else(std::env::temp_dir);
        let timestamp = log_timestamp();
        let base_name = format!("clideck-log-{timestamp}.txt");
        let mut saved_path = None;
        let mut write_error = None;
        for suffix in 0..1000 {
            let file_name = if suffix == 0 {
                base_name.clone()
            } else {
                format!("clideck-log-{timestamp}-{suffix}.txt")
            };
            let candidate = directory.join(&file_name);
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(mut file) => match file.write_all(text.as_bytes()) {
                    Ok(()) => {
                        saved_path = Some(candidate);
                        break;
                    }
                    Err(error) => {
                        let _ = fs::remove_file(&candidate);
                        write_error = Some(error.to_string());
                        break;
                    }
                },
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    write_error = Some(error.to_string());
                    break;
                }
            }
        }
        let Some(path) = saved_path else {
            cx.emit(TerminalEvent::Notice(Err(write_error.unwrap_or_else(|| {
                crate::i18n::tr("无法创建终端日志文件").into()
            }))));
            return;
        };
        let path_text = path.to_string_lossy().into_owned();
        let filename = path.file_name().unwrap_or_default().to_string_lossy();
        cx.write_to_clipboard(ClipboardItem::new_string(path_text));
        cx.emit(TerminalEvent::Notice(Ok(
            crate::i18n::tr("已导出终端日志：{filename}（路径已复制）")
                .replace("{filename}", &filename),
        )));
    }

    fn send_cursor_arrows(&mut self, delta: isize, cx: &mut Context<Self>) -> usize {
        if delta == 0 {
            return 0;
        }
        let Some(session) = &self.session else {
            return 0;
        };
        let modes = session.modes();
        let seq: &[u8] = if delta > 0 {
            if modes.app_cursor {
                b"\x1bOC"
            } else {
                b"\x1b[C"
            }
        } else if modes.app_cursor {
            b"\x1bOD"
        } else {
            b"\x1b[D"
        };
        let steps = delta.unsigned_abs().min(512);
        let mut buf = Vec::with_capacity(seq.len() * steps);
        for _ in 0..steps {
            buf.extend_from_slice(seq);
        }
        if self.write_cursor_navigation(&buf, cx) {
            steps
        } else {
            0
        }
    }

    fn send_vertical_arrows(&mut self, row_delta: i32, cx: &mut Context<Self>) -> usize {
        if row_delta == 0 {
            return 0;
        }
        let Some(session) = &self.session else {
            return 0;
        };
        let modes = session.modes();
        let seq: &[u8] = if row_delta > 0 {
            if modes.app_cursor {
                b"\x1bOB"
            } else {
                b"\x1b[B"
            }
        } else if modes.app_cursor {
            b"\x1bOA"
        } else {
            b"\x1b[A"
        };
        let steps = row_delta.unsigned_abs().min(32) as usize;
        let mut buf = Vec::with_capacity(seq.len() * steps);
        for _ in 0..steps {
            buf.extend_from_slice(seq);
        }
        if self.write_cursor_navigation(&buf, cx) {
            steps
        } else {
            0
        }
    }

    fn schedule_cursor_move_refine(
        &mut self,
        seq: u64,
        target: (i32, usize),
        initial_cursor: (i32, usize),
        last_seen_cursor: (i32, usize),
        phase: CursorMovePhase,
        delay: Duration,
        cx: &mut Context<Self>,
    ) {
        let cancelled = self.cancelled.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            if cancelled.load(Ordering::Acquire) {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                this.refine_cursor_move(seq, target, initial_cursor, last_seen_cursor, phase, cx);
            });
        })
        .detach();
    }

    fn refine_cursor_move(
        &mut self,
        seq: u64,
        target: (i32, usize),
        initial_cursor: (i32, usize),
        last_seen_cursor: (i32, usize),
        phase: CursorMovePhase,
        cx: &mut Context<Self>,
    ) {
        if self.cursor_move_seq != seq || self.display_offset != 0 {
            return;
        }
        let Some(session) = &self.session else {
            return;
        };
        let Ok(snapshot) = session.snapshot() else {
            return;
        };
        let cursor = snapshot.cursor;
        if !cursor.visible {
            return;
        }
        let cur = (cursor.line, cursor.column);
        match phase {
            CursorMovePhase::VerticalJump { settle_polls } => {
                // Fast path: vertical arrows already landed directly on the target row!
                if cur.0 == target.0 {
                    let line_cells = session.line_text_with_cols(cur.0);
                    let delta = count_cursor_steps(&line_cells, cur.1, target.1);
                    if delta != 0 && delta.unsigned_abs() <= 256 {
                        let _ = self.send_cursor_arrows(delta, cx);
                    }
                    return;
                }
                // Still moving or waiting for the CLI to finish rendering the vertical jump:
                // never fire duplicate arrows mid-flight.
                if (cur != last_seen_cursor || (cur == initial_cursor && settle_polls == 0))
                    && settle_polls < 5
                {
                    self.schedule_cursor_move_refine(
                        seq,
                        target,
                        initial_cursor,
                        cur,
                        CursorMovePhase::VerticalJump {
                            settle_polls: settle_polls + 1,
                        },
                        Duration::from_millis(35),
                        cx,
                    );
                    return;
                }
                // Settled on a different row (either CLI ignored Up/Down, or jumped by logical
                // paragraph leaving 1 wrapped row to close): finish cleanly with Left/Right.
                let region_lines = session.cursor_region_lines(cur.0, 16);
                let Some(region) = detect_input_region(&region_lines, cur.0) else {
                    return;
                };
                if target.0 < region.top_line || target.0 > region.bottom_line {
                    return;
                }
                let delta = count_cross_line_steps(&region_lines, &region, cur, target);
                let abs = delta.unsigned_abs();
                if abs == 0 {
                    return;
                }
                let steps = self.send_cursor_arrows(delta, cx);
                if steps > 0 {
                    let delay = Duration::from_millis(if steps > 120 { 80 } else { 45 });
                    self.schedule_cursor_move_refine(
                        seq,
                        target,
                        cur,
                        cur,
                        CursorMovePhase::HorizontalSettle {
                            last_delta_abs: abs,
                            settle_polls: 0,
                        },
                        delay,
                        cx,
                    );
                }
            }
            CursorMovePhase::HorizontalSettle {
                last_delta_abs,
                settle_polls,
            } => {
                if cur == target {
                    return;
                }
                // Wait until the cursor is confirmed stationary (two identical readings) so slow
                // Ink/Node CLIs never receive a second overlapping burst mid-crawl.
                if (cur != last_seen_cursor || (cur == initial_cursor && settle_polls == 0))
                    && settle_polls < 8
                {
                    self.schedule_cursor_move_refine(
                        seq,
                        target,
                        initial_cursor,
                        cur,
                        CursorMovePhase::HorizontalSettle {
                            last_delta_abs,
                            settle_polls: settle_polls + 1,
                        },
                        Duration::from_millis(45),
                        cx,
                    );
                    return;
                }
                if cur == initial_cursor {
                    return;
                }
                if cur.0 == target.0 {
                    let line_cells = session.line_text_with_cols(cur.0);
                    let delta = count_cursor_steps(&line_cells, cur.1, target.1);
                    if delta != 0 && delta.unsigned_abs() <= 80 {
                        let _ = self.send_cursor_arrows(delta, cx);
                    }
                    return;
                }
                let region_lines = session.cursor_region_lines(cur.0, 16);
                let Some(region) = detect_input_region(&region_lines, cur.0) else {
                    return;
                };
                if target.0 < region.top_line || target.0 > region.bottom_line {
                    return;
                }
                let delta = count_cross_line_steps(&region_lines, &region, cur, target);
                let abs = delta.unsigned_abs();
                if abs > 0 && abs < last_delta_abs {
                    let _ = self.send_cursor_arrows(delta, cx);
                }
            }
        }
    }

    /// Move shell/CLI input cursor to the clicked cell inside the active input region.
    /// - Inside multi-line TUI input boxes (`agy`, `codex`, `claude`, etc.), jumps vertically
    ///   first using strictly bounded `Up`/`Down` arrows (instant single-frame jump instead of
    ///   crawling character-by-character across paragraphs, never exceeding box bounds so
    ///   command history is never recalled), then snaps horizontally on the target line.
    /// - In bare shells (`pwsh`, `bash`, `cmd`), uses pure `Left`/`Right` arrows so shell
    ///   command history is never triggered, with stationary-settle micro-correction.
    fn move_cursor_to_click(&mut self, cell: (i32, usize), cx: &mut Context<Self>) -> bool {
        if self.display_offset != 0 {
            return false;
        }
        let Some(session) = &self.session else {
            return false;
        };
        let Ok(snapshot) = session.snapshot() else {
            return false;
        };
        let cursor = snapshot.cursor;
        if !cursor.visible {
            return false;
        }
        self.cursor_move_seq = self.cursor_move_seq.wrapping_add(1);
        let seq = self.cursor_move_seq;

        if cell.0 == cursor.line {
            let line_cells = session.line_text_with_cols(cursor.line);
            let delta = count_cursor_steps(&line_cells, cursor.column, cell.1);
            if delta == 0 {
                return true;
            }
            let _ = self.send_cursor_arrows(delta, cx);
            return true;
        }

        let region_lines = session.cursor_region_lines(cursor.line, 16);
        let Some(region) = detect_input_region(&region_lines, cursor.line) else {
            return false;
        };
        if cell.0 < region.top_line || cell.0 > region.bottom_line {
            return false;
        }
        let Some(target_row) = region.row(cell.0) else {
            return false;
        };
        let target_cells = region_lines
            .iter()
            .find(|info| info.line == cell.0)
            .map(|info| info.cells.as_slice())
            .unwrap_or(&[]);
        let target_col = snap_col_to_char_start(
            target_cells,
            cell.1.clamp(target_row.left_col, target_row.right_col),
        );
        let target = (cell.0, target_col);
        let initial = (cursor.line, cursor.column);

        if let Some(row_delta) = bounded_tui_vertical_jump(&region, cursor.line, target.0) {
            let steps = self.send_vertical_arrows(row_delta, cx);
            if steps > 0 {
                self.schedule_cursor_move_refine(
                    seq,
                    target,
                    initial,
                    initial,
                    CursorMovePhase::VerticalJump { settle_polls: 0 },
                    Duration::from_millis(35),
                    cx,
                );
            }
            return true;
        }

        let delta = count_cross_line_steps(&region_lines, &region, initial, target);
        if delta == 0 {
            return true;
        }
        let steps = self.send_cursor_arrows(delta, cx);
        if steps > 0 {
            let delay = Duration::from_millis(if steps > 120 { 80 } else { 45 });
            self.schedule_cursor_move_refine(
                seq,
                target,
                initial,
                initial,
                CursorMovePhase::HorizontalSettle {
                    last_delta_abs: delta.unsigned_abs(),
                    settle_polls: 0,
                },
                delay,
                cx,
            );
        }
        true
    }

    fn detect_link_at(&self, cell: (i32, usize)) -> Option<(String, usize, usize)> {
        let session = self.session.as_ref()?;
        let line_cells = session.line_text_with_cols(cell.0);
        if let Some((path, start, span)) = self.detect_added_file_at(&line_cells, cell.1) {
            return Some((format!("__clideck_preview__{}", path.display()), start, span));
        }
        detect_link_in_line(&line_cells, cell.1, self.request.spec.cwd.as_deref())
    }

    fn detect_added_file_at(
        &self,
        line_cells: &[(char, usize, usize)],
        column: usize,
    ) -> Option<(PathBuf, usize, usize)> {
        detect_added_file_in_cells(line_cells, column, &self.added_files)
    }

    fn previewable_link_target(&self, target: &str) -> Option<PathBuf> {
        let path = PathBuf::from(target);
        let metadata = fs::metadata(&path).ok()?;
        if metadata.len() > 5 * 1024 * 1024 {
            return None;
        }
        matches!(
            classify_path(&path, metadata.is_dir()),
            ExplorerFileKind::Image
                | ExplorerFileKind::Markdown
                | ExplorerFileKind::Code
                | ExplorerFileKind::Text
        )
        .then_some(path)
    }

    pub(crate) fn record_added_files(
        &mut self,
        paths: &[PathBuf],
        known_dims: Option<(u32, u32)>,
        cx: &mut Context<Self>,
    ) {
        for path in paths {
            if self.added_files.iter().any(|item| item.path == *path) {
                continue;
            }
            let is_image = is_image_path(path);
            let dimensions = known_dims.or_else(|| is_image.then(|| image::image_dimensions(path).ok()).flatten());
            let time_label = current_time_label();
            self.added_files.push(SessionAddedFile {
                seq: self.next_file_seq,
                path: path.clone(),
                is_image,
                dimensions,
                size_bytes: fs::metadata(path).map(|metadata| metadata.len()).unwrap_or(0),
                time_label,
            });
            self.next_file_seq += 1;
        }
        if self.added_files.len() > 24 {
            let excess = self.added_files.len() - 24;
            self.added_files.drain(..excess);
        }
        cx.emit(TerminalEvent::Changed);
    }

    fn open_link_target(&self, target: &str) -> Result<String, String> {
        if target.starts_with("http://") || target.starts_with("https://") {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                std::process::Command::new("cmd.exe")
                    .args(["/D", "/C", "start", "", target])
                    .creation_flags(0x0800_0000)
                    .spawn()
                    .map_err(|e| e.to_string())?;
            }
            return Ok(format!("已在浏览器打开 {target}"));
        }
        let path = std::path::PathBuf::from(target);
        if path.is_dir() {
            cm_pty::external::open_in_explorer(&path)?;
            return Ok(format!("已打开目录 {}", path.display()));
        }
        if path.is_file() {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                std::process::Command::new("cmd.exe")
                    .args(["/D", "/C", "start", "", &path.to_string_lossy()])
                    .creation_flags(0x0800_0000)
                    .spawn()
                    .map_err(|e| e.to_string())?;
            }
            return Ok(format!("已打开文件 {}", path.display()));
        }
        Err(format!("路径不存在：{target}"))
    }

    fn refresh_agent_telemetry(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &self.session else {
            return;
        };
        let state = session.state();
        let title = session.title();
        let prev_status = self.agent.status;
        let prev_subs = self.agent.active_subagents();
        let state_or_title_changed = self.state != state || self.title != title;
        let now = Instant::now();
        let dragging = self.layout_dragging || crate::win_ime::is_window_sizing();
        let should_scan_lines = state_or_title_changed
            || (!dragging
                && self
                    .last_telemetry_scan
                    .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_millis(200)));
        if should_scan_lines {
            let activity = session.activity();
            let lines = session.visible_lines();
            let effectively_focused =
                self.is_active_tab && super::agent_monitor::is_app_window_foreground();
            self.agent.update_from_terminal(
                state,
                title.as_deref(),
                activity,
                &lines,
                effectively_focused,
                now,
            );
            self.last_telemetry_scan = Some(now);
        }
        let changed = state_or_title_changed
            || self.agent.status != prev_status
            || self.agent.active_subagents() != prev_subs;
        self.state = state;
        self.title = title;
        if changed {
            cx.emit(TerminalEvent::Changed);
        }
        if self.agent.status != prev_status
            && matches!(
                self.agent.status,
                AgentStatus::Done | AgentStatus::Attention | AgentStatus::Failed
            )
        {
            cx.emit(TerminalEvent::NeedsAttention);
        }
    }
    pub fn shutdown(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        self.resize_hold = None;
        self.blank_flash_hold = None;
        self.last_populated_frame = None;
        self.cached_snapshot = None;
        self.shaped_frame_cache = None;
        if let Some(session) = &self.session {
            session.resize_handle().next_seq();
        }
        self.session.take();
        self.state = SessionState::Exited(None);
    }

    fn dispatch_resize(
        &mut self,
        target: (u16, u16),
        previous: (u16, u16),
        handle: TerminalResizeHandle,
        handle_seq: u64,
        cx: &mut Context<Self>,
    ) {
        if self.cancelled.load(Ordering::Acquire)
            || !handle.is_latest(handle_seq)
            || (self.metrics.columns, self.metrics.rows) != target
        {
            return;
        }
        if self.layout_dragging || crate::win_ime::is_window_sizing() {
            self.was_layout_dragging = true;
            if self.pending_resize == Some(target) {
                self.pending_resize = None;
                self.resize_seq = self.resize_seq.wrapping_add(1);
            }
            return;
        }
        let Some(session) = self
            .session
            .as_ref()
            .filter(|session| matches!(session.state(), SessionState::Running))
        else {
            return;
        };

        let output_bytes_before = session.activity().output_bytes;
        let is_herdr = self.request.herdr_address.is_some();
        let is_agy = cm_core::presets::find_preset(&self.request.cli_tool)
            .is_some_and(|preset| preset.id == "agy");
        let modes = session.modes();
        let hold_initial_reflow = is_herdr
            || is_agy
            || modes.bracketed_paste
            || modes.kitty_keyboard
            || modes.alternate_screen;
        let generation = session.generation();
        let current_snapshot = self
            .cached_snapshot
            .as_ref()
            .filter(|(cached_generation, _)| *cached_generation == generation)
            .map(|(_, snapshot)| (Arc::clone(snapshot), generation))
            .or_else(|| session.snapshot().ok().map(|s| (Arc::new(s), generation)));
        let pre_snapshot = current_snapshot
            .filter(|(snap, _)| count_non_empty_rows(snap) >= 3)
            .or_else(|| {
                self.last_populated_frame
                    .as_ref()
                    .map(|(snap, snap_gen, _)| (Arc::clone(snap), *snap_gen))
            });
        if let Some((snapshot, snap_gen)) = pre_snapshot {
            let non_empty_rows = count_non_empty_rows(&snapshot);
            if non_empty_rows >= 3 {
                let now = Instant::now();
                let settle_ms = if is_herdr { 340 } else { 260 };
                let settle_deadline = now + Duration::from_millis(settle_ms);
                let deadline = now + Duration::from_millis(1600);
                self.blank_flash_hold = None;
                self.resize_hold = Some(ResizeHold {
                    snapshot: Arc::clone(&snapshot),
                    snapshot_generation: snap_gen,
                    held_non_empty: non_empty_rows,
                    hold_initial_reflow,
                    settle_deadline,
                    deadline,
                    entered_blank: false,
                });
                if hold_initial_reflow {
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(settle_ms + 15))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if this
                                .resize_hold
                                .as_ref()
                                .is_some_and(|hold| {
                                    hold.hold_initial_reflow
                                        && !hold.entered_blank
                                        && Instant::now() >= hold.settle_deadline
                                })
                            {
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(1620))
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        if this
                            .resize_hold
                            .as_ref()
                            .is_some_and(|hold| Instant::now() >= hold.deadline)
                        {
                            this.resize_hold = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
        let verify_width = should_verify_width_redraw(previous.0, target.0, is_herdr, is_agy);
        let view_seq = self.resize_seq;
        let cancelled = self.cancelled.clone();
        let worker_cancelled = cancelled.clone();
        let verify_handle = handle.clone();
        self.agent.note_resize(Instant::now());
        self.pending_resize = None;
        self.synced_size = Some(target);

        let resize = cx
            .background_executor()
            .spawn(async move {
                if worker_cancelled.load(Ordering::Acquire) || !handle.is_latest(handle_seq) {
                    return (Ok(false), false);
                }
                if crate::win_ime::is_window_sizing() {
                    return (Ok(false), true);
                }
                (handle.apply_if_latest(handle_seq, target.0, target.1), false)
            });
        cx.spawn(async move |this, cx| {
            let (resize_result, deferred_for_window_drag) = resize.await;
            if deferred_for_window_drag {
                let _ = this.update(cx, |this, cx| {
                    if !cancelled.load(Ordering::Acquire)
                        && !this.cancelled.load(Ordering::Acquire)
                        && this.resize_seq == view_seq
                        && verify_handle.is_latest(handle_seq)
                        && this.synced_size == Some(target)
                    {
                        this.synced_size = Some(previous);
                        this.pending_resize = None;
                        this.was_layout_dragging = true;
                        this.resize_hold = None;
                        cx.notify();
                    }
                });
                return;
            }
            if !matches!(resize_result, Ok(true)) {
                return;
            }

            if verify_width {
                cx.background_executor()
                    .timer(Duration::from_millis(850))
                    .await;
                let should_nudge = this
                    .update(cx, |this, _| {
                        !cancelled.load(Ordering::Acquire)
                            && !this.cancelled.load(Ordering::Acquire)
                            && !this.layout_dragging
                            && !crate::win_ime::is_window_sizing()
                            && this.resize_seq == view_seq
                            && this.pending_resize.is_none()
                            && this.synced_size == Some(target)
                            && (this.metrics.columns, this.metrics.rows) == target
                            && matches!(this.state, SessionState::Running)
                            && verify_handle.is_latest(handle_seq)
                            && this.session.as_ref().is_some_and(|session| {
                                matches!(session.state(), SessionState::Running)
                                    && session.activity().output_bytes == output_bytes_before
                            })
                    })
                    .unwrap_or(false);
                if should_nudge {
                    let nudge_cancelled = cancelled.clone();
                    let nudge = cx.background_executor().spawn(async move {
                        if nudge_cancelled.load(Ordering::Acquire)
                            || !verify_handle.is_latest(handle_seq)
                        {
                            return Ok(false);
                        }
                        verify_handle.nudge_if_latest(handle_seq, target.0, target.1)
                    });
                    let _ = nudge.await;
                }
            }

            let _ = this.update(cx, |this, cx| {
                if !this.cancelled.load(Ordering::Acquire) && this.resize_seq == view_seq {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn reset_terminal(&mut self, cx: &mut Context<Self>) {
        self.resize_hold = None;
        self.blank_flash_hold = None;
        self.last_populated_frame = None;
        self.cached_snapshot = None;
        self.shaped_frame_cache = None;
        let Some(session) = &self.session else {
            return;
        };
        if let Err(error) = session.reset_terminal_state() {
            cx.emit(TerminalEvent::Notice(Err(error)));
            return;
        }
        self.display_offset = 0;
        self.selecting = None;
        self.selection_anchor = None;
        self.pending_click_cursor = None;
        self.cursor_move_seq = self.cursor_move_seq.wrapping_add(1);
        self.composition = Composition::default();
        self.highlight_line = None;
        self.hovered_link = None;
        self.search_matches.clear();
        self.search_index = 0;
        self.wheel_remainder = 0.;
        self.pending_resize = None;
        self.resize_seq = self.resize_seq.wrapping_add(1);

        if matches!(session.state(), SessionState::Running)
            && !self.layout_dragging
            && !crate::win_ime::is_window_sizing()
        {
            let (cols, rows) = self.synced_size.unwrap_or(self.spawned_size);
            if cols > 24 {
                self.synced_size = Some((cols, rows));
                let cancelled = self.cancelled.clone();
                let target = (cols, rows);
                let view_seq = self.resize_seq;
                let handle = session.resize_handle();
                let handle_seq = handle.next_seq();
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(35))
                        .await;
                    let should_nudge = this
                        .update(cx, |this, _| {
                            !cancelled.load(Ordering::Acquire)
                                && !this.cancelled.load(Ordering::Acquire)
                                && !this.layout_dragging
                                && !crate::win_ime::is_window_sizing()
                                && this.synced_size == Some(target)
                                && this.resize_seq == view_seq
                                && this.pending_resize.is_none()
                                && (this.metrics.columns, this.metrics.rows) == target
                                && handle.is_latest(handle_seq)
                                && this.session.as_ref().is_some_and(|session| {
                                    matches!(session.state(), SessionState::Running)
                                })
                                && this.bounds.is_some_and(|bounds| {
                                    should_sync_pty_bounds(
                                        f32::from(bounds.size.width) + 24.,
                                        f32::from(bounds.size.height) + 18.,
                                    )
                                })
                        })
                        .unwrap_or(false);
                    if should_nudge {
                        let nudge_cancelled = cancelled.clone();
                        let worker = cx.background_executor().spawn(async move {
                            if nudge_cancelled.load(Ordering::Acquire)
                                || !handle.is_latest(handle_seq)
                            {
                                return Ok(false);
                            }
                            handle.nudge_if_latest(handle_seq, target.0, target.1)
                        });
                        let _ = worker.await;
                        let _ = this.update(cx, |this, cx| {
                            if !this.cancelled.load(Ordering::Acquire)
                                && this.resize_seq == view_seq
                            {
                                cx.notify();
                            }
                        });
                    }
                })
                .detach();
            }
        }
        cx.emit(TerminalEvent::Notice(Ok(
            crate::i18n::tr("已重置终端状态").into(),
        )));
        cx.notify();
    }

    pub fn running(&self) -> bool {
        matches!(self.state, SessionState::Running)
    }
    fn write(&mut self, bytes: &[u8], cx: &mut Context<Self>) -> bool {
        let written = self.write_local(bytes, cx);
        if written && self.broadcast_active && self.is_active_tab {
            cx.emit(TerminalEvent::BroadcastBytes(bytes.to_vec()));
        }
        written
    }
    fn send_key(&mut self, key: &SendKey, _: &mut Window, cx: &mut Context<Self>) {
        if !self.composition.text.is_empty() {
            cx.propagate();
            return;
        }
        if key.control
            && key.key == "c"
            && self
                .session
                .as_ref()
                .and_then(|s| s.selected_text())
                .is_some_and(|s| !s.is_empty())
        {
            if self.copy(cx) {
                cx.emit(TerminalEvent::Copied);
            }
            return;
        }
        if key.control && key.key == "v" {
            self.paste(cx);
            return;
        }
        if key.shift && !key.control && !key.alt {
            let Some(session) = &self.session else {
                return;
            };
            if !session.modes().alternate_screen {
                match key.key.as_str() {
                    "pageup" => {
                        let _ = session.scroll_display((self.metrics.rows as i32 / 2).max(1));
                    }
                    "pagedown" => {
                        let _ = session.scroll_display(-(self.metrics.rows as i32 / 2).max(1));
                    }
                    "home" => {
                        let _ = session.scroll_to_top();
                    }
                    "end" => {
                        let _ = session.scroll_to_bottom();
                    }
                    _ => {}
                }
                if matches!(key.key.as_str(), "pageup" | "pagedown" | "home" | "end") {
                    self.display_offset = session
                        .snapshot()
                        .map(|snapshot| snapshot.display_offset)
                        .unwrap_or(self.display_offset);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
            }
        }
        if key.key == "enter" && !key.control && !key.alt && !key.shift {
            if let Some(session) = &self.session {
                let (line, text) = session.cursor_anchor();
                self.agent.record_user_prompt(&text, Some(line));
            }
        }
        let modes = self
            .session
            .as_ref()
            .map(|s| s.modes())
            .unwrap_or_default();
        let stale_windows_shell_prompt = self
            .session
            .as_ref()
            .is_some_and(|session| {
                modes.kitty_keyboard
                    && !modes.alternate_screen
                    && session.is_at_windows_shell_prompt()
            });
        if stale_windows_shell_prompt {
            if let Some(session) = &self.session {
                let _ = session.disarm_stale_input_modes();
            }
        }
        let win32_powershell = self.request.herdr_address.is_none()
            && matches!(
                detect_shell_kind(&self.request.spec.exe),
                TerminalShellKind::PowerShell
            );
        if let Some(bytes) = encode_key_with_context(
            &key.key,
            KeyModifiers {
                control: key.control,
                alt: key.alt,
                shift: key.shift,
            },
            KeyEncodingContext {
                app_cursor: modes.app_cursor && !stale_windows_shell_prompt,
                kitty_keyboard: modes.kitty_keyboard && !stale_windows_shell_prompt,
                bracketed_paste: modes.bracketed_paste && !stale_windows_shell_prompt,
                alternate_screen: modes.alternate_screen,
                win32_powershell,
            },
        ) {
            self.write(&bytes, cx);
        }
        cx.stop_propagation();
    }

    fn select_all_action(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.select_all(cx);
        cx.stop_propagation();
    }

    fn clear_scrollback_action(
        &mut self,
        _: &ClearScrollback,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_scrollback(cx);
        cx.stop_propagation();
    }
    pub fn copy(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(text) = self
            .session
            .as_ref()
            .and_then(|s| s.selected_text())
            .filter(|s| !s.is_empty())
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            return true;
        }
        false
    }
    pub fn paste(&mut self, cx: &mut Context<Self>) {
        match clipboard_media::probe_clipboard(false) {
            ClipboardProbe::Files(paths) => {
                let all_images = paths.iter().all(|p| is_image_path(p));
                self.record_added_files(&paths, None, cx);
                self.paste_paths(&paths, all_images, cx);
                return;
            }
            ClipboardProbe::Image => {
                self.paste_clipboard_image_async(cx);
                return;
            }
            ClipboardProbe::Text | ClipboardProbe::Empty => {}
        }
        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
            self.paste_raw_text(&text, cx);
        }
    }

    pub fn paste_image_only(&mut self, cx: &mut Context<Self>) -> bool {
        match clipboard_media::probe_clipboard(true) {
            ClipboardProbe::Image => {
                self.paste_clipboard_image_async(cx);
                true
            }
            ClipboardProbe::Files(paths) if !paths.is_empty() => {
                self.record_added_files(&paths, None, cx);
                self.paste_paths(&paths, true, cx);
                true
            }
            _ => false,
        }
    }

    fn paste_paths(&mut self, paths: &[PathBuf], as_image_attachment: bool, cx: &mut Context<Self>) {
        let shell = detect_shell_kind(&self.request.spec.exe);
        let style = detect_image_paste_style(&self.request.cli_tool, self.title.as_deref());
        let formatted = format_paths_for_terminal(paths, shell, style, as_image_attachment);
        if formatted.is_empty() {
            return;
        }
        self.paste_raw_text(&formatted, cx);
    }

    pub(crate) fn insert_path(
        &mut self,
        path: &Path,
        as_image_attachment: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let formatted = format_paths_for_terminal(
            &[path.to_path_buf()],
            detect_shell_kind(&self.request.spec.exe),
            detect_image_paste_style(&self.request.cli_tool, self.title.as_deref()),
            as_image_attachment,
        );
        if formatted.is_empty() {
            return false;
        }
        if !path.is_dir() {
            self.record_added_files(&[path.to_path_buf()], None, cx);
        }
        self.paste_raw_text(&formatted, cx);
        true
    }

    fn paste_external_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let all_images = paths.iter().all(|p| is_image_path(p));
        self.record_added_files(paths, None, cx);
        self.paste_paths(paths, all_images, cx);
        let label = if paths.len() == 1 {
            let name = paths[0]
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("文件");
            if all_images {
                format!("已插入图片：{name}")
            } else {
                format!("已插入路径：{name}")
            }
        } else if all_images {
            format!("已插入 {} 张图片路径", paths.len())
        } else {
            format!("已插入 {} 个文件路径", paths.len())
        };
        cx.emit(TerminalEvent::Notice(Ok(label)));
    }

    fn paste_clipboard_image_async(&mut self, cx: &mut Context<Self>) {
        let dir = self.clipboard_dir.clone();
        let cancelled = self.cancelled.clone();
        let worker = cx
            .background_executor()
            .spawn(async move { clipboard_media::capture_clipboard_image_to_png(&dir) });
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            if cancelled.load(Ordering::Acquire) {
                return;
            }
            let _ = this.update(cx, |view, cx| match result {
                Ok(saved) => {
                    view.record_added_files(std::slice::from_ref(&saved.path), Some((saved.width, saved.height)), cx);
                    view.paste_paths(&[saved.path], true, cx);
                    cx.emit(TerminalEvent::Notice(Ok(format!(
                        "已粘贴剪贴板图片 ({}×{})",
                        saved.width, saved.height
                    ))));
                }
                Err(err) => {
                    cx.emit(TerminalEvent::Notice(Err(err)));
                }
            });
        })
        .detach();
    }
    fn cell(&self, position: Point<Pixels>) -> (i32, usize) {
        let origin = self.bounds.map(|b| b.origin).unwrap_or_default();
        let (column, row) = self.metrics.clamped_cell(
            f32::from(position.x - origin.x),
            f32::from(position.y - origin.y),
        );
        (row as i32 - self.display_offset as i32, column)
    }
    fn mouse(
        &self,
        position: Point<Pixels>,
        button: u8,
        release: bool,
        modifiers: Modifiers,
    ) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let modes = session.modes();
        if !modes.mouse_reporting || modifiers.shift {
            return false;
        }
        let (line, column) = self.cell(position);
        let bytes = mouse_sequence(
            button,
            column,
            (line + self.display_offset as i32).max(0) as usize,
            release,
            modes.sgr_mouse,
            key_modifiers(modifiers),
        );
        let _ = session.write_bytes(&bytes);
        true
    }
    fn terminal_font(&self) -> Font {
        Font {
            fallbacks: Some(FontFallbacks::from_fonts(vec![
                "Cascadia Mono".into(),
                "JetBrains Mono".into(),
                "Consolas".into(),
                "HarmonyOS Sans".into(),
                "Noto Sans SC".into(),
                "MiSans".into(),
                "Microsoft YaHei UI".into(),
                "Segoe UI Emoji".into(),
            ])),
            features: FontFeatures(Arc::new(vec![("calt".into(), 0), ("liga".into(), 0)])),
            ..font(self.font_family.clone())
        }
    }
    fn paint_grid(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let font = self.terminal_font();
        let font_size = px(self.font_size.round().max(9.));
        let ts = window.text_system();
        let font_id = ts.resolve_font(&font);
        let width = ts
            .advance(font_id, font_size, 'M')
            .map(|s| f32::from(s.width).round())
            .unwrap_or((f32::from(font_size) * 0.6).round())
            .max(5.);
        let raw_line_height =
            f32::from(ts.ascent(font_id, font_size) + ts.descent(font_id, font_size))
                .max(f32::from(font_size));
        let height = (raw_line_height * self.line_height.clamp(1.0, 2.2))
            .ceil()
            .max(f32::from(font_size) + 3.);
        let metrics = GridMetrics::new(
            f32::from(bounds.size.width) - 24.,
            f32::from(bounds.size.height) - 18.,
            width,
            height,
        );
        let grid_bounds = Bounds::new(
            bounds.origin + point(px(10.), px(9.)),
            size(
                (bounds.size.width - px(24.)).max(px(1.)),
                (bounds.size.height - px(18.)).max(px(1.)),
            ),
        );
        self.bounds = Some(grid_bounds);
        if !self.transparent_bg {
            window.paint_quad(fill(bounds, self.term_colors.bg));
        }
        self.metrics = metrics;
        let bounds_valid = should_sync_pty_bounds(
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
        );
        let actively_dragging = self.layout_dragging || crate::win_ime::is_window_sizing();
        if actively_dragging {
            if let Some(session) = &self.session {
                if bounds_valid {
                    session.set_cell_size(width.round() as u16, height.round() as u16);
                }
                if !self.was_layout_dragging {
                    session.resize_handle().next_seq();
                }
            }
            self.was_layout_dragging = true;
            if self.pending_resize.take().is_some() {
                self.resize_seq = self.resize_seq.wrapping_add(1);
            }
        } else if self.session.is_some() && bounds_valid {
            let target = (metrics.columns, metrics.rows);
            if let Some(session) = &self.session {
                session.set_cell_size(width.round() as u16, height.round() as u16);
            }
            let just_finished_drag = std::mem::take(&mut self.was_layout_dragging);
            if self.synced_size.is_none() {
                self.pending_resize = None;
            if target == self.spawned_size {
                    self.synced_size = Some(target);
                } else if self
                    .session
                    .as_ref()
                    .is_some_and(|session| matches!(session.state(), SessionState::Running))
                {
                    self.resize_seq = self.resize_seq.wrapping_add(1);
                    let handle = self.session.as_ref().unwrap().resize_handle();
                    let handle_seq = handle.next_seq();
                    self.dispatch_resize(target, self.spawned_size, handle, handle_seq, cx);
                } else {
                    self.synced_size = Some(target);
                }
            } else if self.synced_size != Some(target) {
                if self.pending_resize != Some(target) {
                    self.pending_resize = Some(target);
                    self.resize_seq = self.resize_seq.wrapping_add(1);
                    let view_seq = self.resize_seq;
                    let previous = self.synced_size.unwrap_or(self.spawned_size);
                    let handle = self.session.as_ref().unwrap().resize_handle();
                    let handle_seq = handle.next_seq();
                    let cancelled = self.cancelled.clone();
                    let delay = resize_debounce_ms(
                        just_finished_drag,
                        self.request.herdr_address.is_some(),
                    );
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(delay))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            let valid = !cancelled.load(Ordering::Acquire)
                                && !this.cancelled.load(Ordering::Acquire)
                                && this.resize_seq == view_seq
                                && handle.is_latest(handle_seq)
                                && !this.layout_dragging
                                && !crate::win_ime::is_window_sizing()
                                && this.pending_resize == Some(target)
                                && (this.metrics.columns, this.metrics.rows) == target
                                && this.bounds.is_some_and(|bounds| {
                                    should_sync_pty_bounds(
                                        f32::from(bounds.size.width) + 24.,
                                        f32::from(bounds.size.height) + 18.,
                                    )
                                })
                                && this.session.as_ref().is_some_and(|session| {
                                    matches!(session.state(), SessionState::Running)
                                });
                            if !valid {
                                if this.resize_seq == view_seq
                                    && this.pending_resize == Some(target)
                                {
                                    this.pending_resize = None;
                                    this.resize_seq = this.resize_seq.wrapping_add(1);
                                    if let Some(session) = &this.session {
                                        session.resize_handle().next_seq();
                                    }
                                }
                                return;
                            }
                            this.dispatch_resize(target, previous, handle, handle_seq, cx);
                        });
                    })
                    .detach();
                }
            } else if self.pending_resize.take().is_some() {
                self.resize_seq = self.resize_seq.wrapping_add(1);
                if let Some(session) = &self.session {
                    session.resize_handle().next_seq();
                }
            }
        } else if self.pending_resize.take().is_some() {
            self.resize_seq = self.resize_seq.wrapping_add(1);
            if let Some(session) = &self.session {
                session.resize_handle().next_seq();
            }
        }
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let (live_snapshot, generation) = if actively_dragging
            && let Some((cached_generation, snapshot)) = &self.cached_snapshot
        {
            // Keep split/window drags locked to cached GPU/DirectWrite frames instead of
            // locking the PTY grid and re-shaping 40+ rows on every mouse-move tick.
            (Arc::clone(snapshot), *cached_generation)
        } else {
            let generation = session.generation();
            if let Some((cached_generation, snapshot)) = &self.cached_snapshot
                && *cached_generation == generation
            {
                (Arc::clone(snapshot), generation)
            } else {
                let Some(snapshot) = session.snapshot().ok().map(Arc::new) else {
                    return;
                };
                self.cached_snapshot = Some((generation, Arc::clone(&snapshot)));
                (snapshot, generation)
            }
        };
        let now = Instant::now();
        let live_rows = count_non_empty_rows(&live_snapshot);
        let hold_action = self.resize_hold.as_mut().map(|hold| {
            advance_resize_hold(
                &mut hold.entered_blank,
                hold.hold_initial_reflow,
                hold.held_non_empty,
                live_rows,
                now < hold.settle_deadline,
                now < hold.deadline,
            )
        });
        let (snapshot, snapshot_generation) = match hold_action {
            Some(ResizeHoldAction::HoldFrozen) => {
                let hold = self.resize_hold.as_ref().expect("resize hold remains armed");
                (Arc::clone(&hold.snapshot), hold.snapshot_generation)
            }
            Some(ResizeHoldAction::PassThroughKeepArmed) => {
                (Arc::clone(&live_snapshot), generation)
            }
            Some(ResizeHoldAction::Release) => {
                self.resize_hold = None;
                (Arc::clone(&live_snapshot), generation)
            }
            None if !actively_dragging => {
                if live_rows == 0 {
                    if let Some((held_snap, held_gen, deadline)) = &self.blank_flash_hold {
                        if now < *deadline {
                            (Arc::clone(held_snap), *held_gen)
                        } else {
                            self.blank_flash_hold = None;
                            self.last_populated_frame = None;
                            (live_snapshot, generation)
                        }
                    } else if let Some((prev_snap, prev_gen, prev_rows)) =
                        &self.last_populated_frame
                        && *prev_rows >= 4
                    {
                        // Coalesce unsynchronized ED2(2J)/ED3(3J) full-screen clears
                        // (e.g. agy redraws without DEC 2026 sync) for up to 110ms so
                        // the user never sees a brief black flash before the new frame.
                        let deadline = now + Duration::from_millis(110);
                        let held_snap = Arc::clone(prev_snap);
                        let held_gen = *prev_gen;
                        self.blank_flash_hold = Some((Arc::clone(&held_snap), held_gen, deadline));
                        cx.spawn(async move |this, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(120))
                                .await;
                            let _ = this.update(cx, |this, cx| {
                                if this
                                    .blank_flash_hold
                                    .as_ref()
                                    .is_some_and(|(_, _, deadline)| Instant::now() >= *deadline)
                                {
                                    this.blank_flash_hold = None;
                                    this.last_populated_frame = None;
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                        (held_snap, held_gen)
                    } else {
                        (live_snapshot, generation)
                    }
                } else {
                    self.blank_flash_hold = None;
                    if live_rows >= 4 {
                        self.last_populated_frame =
                            Some((Arc::clone(&live_snapshot), generation, live_rows));
                    } else {
                        self.last_populated_frame = None;
                    }
                    (live_snapshot, generation)
                }
            }
            None => (live_snapshot, generation),
        };
        let frame_key = ShapedFrameKey {
            snapshot_ptr: Arc::as_ptr(&snapshot) as usize,
            snapshot_generation,
            font_family: self.font_family.clone(),
            font_size_bits: self.font_size.round().max(9.).to_bits(),
            cell_w_bits: metrics.width.to_bits(),
            palette_hash: terminal_palette_hash(&self.term_colors),
            composition_text: self.composition.text.clone(),
            composition_text_color: self.theme.text,
            composition_underline_color: self.theme.accent,
        };
        if self
            .shaped_frame_cache
            .as_ref()
            .is_none_or(|cached| cached.key != frame_key)
        {
            let rows = shape_snapshot_rows(
                &snapshot,
                &font,
                font_size,
                px(metrics.width),
                &self.term_colors,
                window,
            );
            let composition = if self.composition.text.is_empty() {
                None
            } else {
                let text: SharedString = self.composition.text.clone().into();
                let style = TextRun {
                    len: text.len(),
                    font: font.clone(),
                    color: self.theme.text,
                    background_color: None,
                    underline: Some(UnderlineStyle {
                        color: Some(self.theme.accent),
                        thickness: px(1.),
                        wavy: false,
                    }),
                    strikethrough: None,
                };
                Some(window.text_system().shape_line(text, font_size, &[style], None))
            };
            self.shaped_frame_cache = Some(CachedShapedFrame {
                key: frame_key,
                rows,
                composition,
            });
        }
        let cached_frame = self
            .shaped_frame_cache
            .as_ref()
            .expect("terminal frame cache was populated");
        let shaped_rows = &cached_frame.rows;
        let shaped_composition = cached_frame.composition.as_ref();
        self.display_offset = snapshot.display_offset;
        self.frames += 1;
        let cw = px(metrics.width);
        let ch = px(metrics.height);
        let focused = self.focus.is_focused(window);
        window.with_content_mask(
            Some(ContentMask {
                bounds: grid_bounds,
            }),
            |window| {
                for (row, cells) in snapshot.cells.iter().enumerate() {
                    let y = grid_bounds.top() + ch * row as f32;
                    for bg in background_runs(cells) {
                        if bg.color.is_some() || bg.ansi.is_some() || bg.inverse {
                            let bg_color = resolve_cell_color(
                                bg.ansi,
                                bg.color,
                                &self.term_colors.ansi,
                                if bg.inverse {
                                    self.term_colors.fg
                                } else {
                                    self.term_colors.bg
                                },
                            );
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(grid_bounds.left() + cw * bg.start as f32, y),
                                    size(cw * (bg.end - bg.start) as f32, ch),
                                ),
                                bg_color,
                            ));
                        }
                    }
                    let row_line = row as i32 - snapshot.display_offset as i32;
                    if self
                        .highlight_line
                        .is_some_and(|(hl, until)| hl == row_line && Instant::now() < until)
                    {
                        window.paint_quad(fill(
                            Bounds::new(
                                point(grid_bounds.left(), y),
                                size(grid_bounds.size.width, ch),
                            ),
                            self.theme.accent.opacity(0.20),
                        ));
                        window.paint_quad(fill(
                            Bounds::new(point(grid_bounds.left(), y), size(px(3.), ch)),
                            self.theme.accent,
                        ));
                    }
                    if !self.search_matches.is_empty() {
                        let line = row as i32 - snapshot.display_offset as i32;
                        for (idx, &(match_line, start_col, span)) in
                            self.search_matches.iter().enumerate()
                        {
                            if match_line == line {
                                let highlight: Hsla = gpui::rgb(0xf59e0b).into();
                                let alpha = if idx == self.search_index { 0.56 } else { 0.24 };
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(
                                            grid_bounds.left() + cw * start_col as f32,
                                            y,
                                        ),
                                        size(cw * span as f32, ch),
                                    ),
                                    highlight.opacity(alpha),
                                ));
                            }
                        }
                    }
                    if let Some(selection) = snapshot.selection_range {
                        let line = row as i32 - snapshot.display_offset as i32;
                        if line >= selection.start_line && line <= selection.end_line {
                            let start = if selection.block || line == selection.start_line {
                                selection.start_column
                            } else {
                                0
                            };
                            let end = if selection.block || line == selection.end_line {
                                selection.end_column + 1
                            } else {
                                cells.len()
                            };
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(grid_bounds.left() + cw * start as f32, y),
                                    size(cw * end.saturating_sub(start) as f32, ch),
                                ),
                                self.theme.accent.opacity(0.32),
                            ));
                        }
                    }
                    for (start, line) in &shaped_rows[row] {
                        let _ = line.paint(
                            point(grid_bounds.left() + cw * *start as f32, y),
                            ch,
                            window,
                            cx,
                        );
                    }
                    if let Some((link_line, start_col, span)) = self.hovered_link {
                        let line = row as i32 - snapshot.display_offset as i32;
                        if link_line == line {
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(
                                        grid_bounds.left() + cw * start_col as f32,
                                        y + ch - px(1.5),
                                    ),
                                    size(cw * span as f32, px(1.5)),
                                ),
                                self.theme.accent,
                            ));
                        }
                    }
                }
                let cursor = snapshot.cursor;
                let cursor_bounds = Bounds::new(
                    point(
                        grid_bounds.left() + cw * cursor.column as f32,
                        grid_bounds.top() + ch * cursor.line as f32,
                    ),
                    size(cw, ch),
                );
                self.cursor_bounds = Some(cursor_bounds);
                if cursor.visible && cursor.line >= 0 && cursor.line < metrics.rows as i32 {
                    if !self.composition.text.is_empty() {
                        let line = shaped_composition
                            .expect("nonempty composition has a cached shaped line");
                        let preedit_w = (line.width + px(4.)).max(cw);
                        window.paint_quad(fill(
                            Bounds::new(cursor_bounds.origin, size(preedit_w, ch)),
                            self.theme.pane,
                        ));
                        let _ = line.paint(cursor_bounds.origin, ch, window, cx);
                    } else if focused {
                        use cm_terminal::session::CursorShape;
                        let mut rect = cursor_bounds;
                        let effective_shape = match cursor.shape {
                            CursorShape::Block => match self.cursor_style.as_str() {
                                "beam" => CursorShape::Beam,
                                "underline" => CursorShape::Underline,
                                _ => CursorShape::Block,
                            },
                            other => other,
                        };
                        match effective_shape {
                            CursorShape::Beam => rect.size.width = px(2.),
                            CursorShape::Underline => {
                                rect.origin.y += ch - px(2.);
                                rect.size.height = px(2.);
                            }
                            CursorShape::Hidden => rect.size.width = px(0.),
                            _ => {}
                        }
                        window.paint_quad(fill(rect, self.term_colors.cursor.opacity(0.78)));
                    } else {
                        for rect in [
                            Bounds::new(cursor_bounds.origin, size(cw, px(1.))),
                            Bounds::new(
                                point(cursor_bounds.left(), cursor_bounds.bottom() - px(1.)),
                                size(cw, px(1.)),
                            ),
                            Bounds::new(cursor_bounds.origin, size(px(1.), ch)),
                            Bounds::new(
                                point(cursor_bounds.right() - px(1.), cursor_bounds.top()),
                                size(px(1.), ch),
                            ),
                        ] {
                            window.paint_quad(fill(rect, self.theme.muted));
                        }
                    }
                }
            },
        );
        if snapshot.scrollback_lines > 0 {
            paint_scrollbar(&snapshot, bounds, window, self.theme.muted);
        }
    }
}

fn should_sync_pty_bounds(width: f32, height: f32) -> bool {
    width.is_finite() && height.is_finite() && width >= 120. && height >= 60.
}

fn count_non_empty_rows(snapshot: &RenderSnapshot) -> usize {
    snapshot
        .cells
        .iter()
        .filter(|row| {
            row.iter().any(|cell| {
                !cell.wide_char_spacer && !cell.character.is_whitespace()
            })
        })
        .count()
}

fn should_hold_resize_frame(
    held_non_empty: usize,
    live_non_empty: usize,
    within_deadline: bool,
) -> bool {
    if !within_deadline || held_non_empty < 3 {
        return false;
    }
    if held_non_empty >= 6 {
        live_non_empty < (held_non_empty / 2).max(5)
    } else {
        live_non_empty <= 2
    }
}

fn advance_resize_hold(
    entered_blank: &mut bool,
    hold_initial_reflow: bool,
    held_non_empty: usize,
    live_non_empty: usize,
    before_settle_deadline: bool,
    within_deadline: bool,
) -> ResizeHoldAction {
    if !within_deadline {
        return ResizeHoldAction::Release;
    }
    if should_hold_resize_frame(held_non_empty, live_non_empty, true) {
        *entered_blank = true;
        return ResizeHoldAction::HoldFrozen;
    }
    if *entered_blank {
        return ResizeHoldAction::Release;
    }
    if hold_initial_reflow && before_settle_deadline {
        return ResizeHoldAction::HoldFrozen;
    }
    if hold_initial_reflow {
        return ResizeHoldAction::Release;
    }
    ResizeHoldAction::PassThroughKeepArmed
}

fn resize_debounce_ms(just_finished_drag: bool, is_herdr: bool) -> u64 {
    if just_finished_drag {
        20
    } else if is_herdr {
        200
    } else {
        110
    }
}

fn should_verify_width_redraw(prev_cols: u16, next_cols: u16, is_herdr: bool, is_agy: bool) -> bool {
    (is_herdr || is_agy)
        && next_cols > 24
        && next_cols > prev_cols
        && next_cols - prev_cols >= 24
}

fn key_modifiers(m: Modifiers) -> KeyModifiers {
    KeyModifiers {
        control: m.control,
        alt: m.alt,
        shift: m.shift,
    }
}
fn resolve_cell_color(
    ansi: Option<u8>,
    c: Option<cm_terminal::ColorSnapshot>,
    palette: &[Hsla; 16],
    fallback: Hsla,
) -> Hsla {
    if let Some(idx) = ansi.filter(|i| (*i as usize) < 16) {
        return palette[idx as usize];
    }
    c.map(|c| gpui::rgb(((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32).into())
        .unwrap_or(fallback)
}
struct GridTextRun {
    start: usize,
    columns: usize,
    text: String,
    positions: Vec<(usize, usize)>,
}
fn text_runs(cells: &[CellSnapshot]) -> Vec<GridTextRun> {
    let mut runs: Vec<GridTextRun> = Vec::new();
    let mut previous: Option<&CellSnapshot> = None;
    for (column, cell) in cells.iter().enumerate() {
        if cell.wide_char_spacer {
            continue;
        }
        let same = previous.is_some_and(|p| {
            p.foreground == cell.foreground
                && p.background == cell.background
                && p.fg_ansi == cell.fg_ansi
                && p.bg_ansi == cell.bg_ansi
                && p.bold == cell.bold
                && p.italic == cell.italic
                && p.underline == cell.underline
                && p.inverse == cell.inverse
        });
        if !same || runs.is_empty() {
            runs.push(GridTextRun {
                start: column,
                columns: 0,
                text: String::new(),
                positions: vec![],
            });
        }
        let run = runs.last_mut().unwrap();
        run.positions.push((run.text.len(), column - run.start));
        run.text.push(cell.character);
        run.text.extend(&cell.combining);
        run.columns = column - run.start + if cell.wide { 2 } else { 1 };
        previous = Some(cell);
    }
    runs
}

fn terminal_palette_hash(colors: &TerminalColors) -> u64 {
    let mut hasher = DefaultHasher::new();
    colors.fg.hash(&mut hasher);
    colors.bg.hash(&mut hasher);
    colors.ansi.hash(&mut hasher);
    hasher.finish()
}

fn shape_snapshot_rows(
    snapshot: &RenderSnapshot,
    font: &Font,
    font_size: Pixels,
    cell_width: Pixels,
    term_colors: &TerminalColors,
    window: &mut Window,
) -> Vec<Vec<(usize, gpui::ShapedLine)>> {
    snapshot
        .cells
        .iter()
        .map(|cells| {
            text_runs(cells)
                .into_iter()
                .map(|run| {
                    let cell = &cells[run.start];
                    let mut run_font = font.clone();
                    if cell.bold {
                        run_font = run_font.bold();
                    }
                    if cell.italic {
                        run_font = run_font.italic();
                    }
                    let fg_ansi = if cell.inverse {
                        cell.bg_ansi
                    } else {
                        cell.fg_ansi
                    };
                    let foreground = resolve_cell_color(
                        fg_ansi,
                        colors(cell).0,
                        &term_colors.ansi,
                        if cell.inverse {
                            term_colors.bg
                        } else {
                            term_colors.fg
                        },
                    );
                    let text: SharedString = run.text.into();
                    let style = TextRun {
                        len: text.len(),
                        font: run_font,
                        color: foreground,
                        background_color: None,
                        underline: cell.underline.then_some(UnderlineStyle {
                            color: Some(foreground),
                            thickness: px(1.),
                            wavy: false,
                        }),
                        strikethrough: None,
                    };
                    let mut line = window.text_system().shape_line(text, font_size, &[style], None);
                    let mut shaped_runs = line.runs.clone();
                    for shaped in &mut shaped_runs {
                        let mut cluster: Option<(usize, Pixels)> = None;
                        for glyph in &mut shaped.glyphs {
                            let original = glyph.position.x;
                            let index = glyph.index;
                            let slot = run
                                .positions
                                .partition_point(|(byte, _)| *byte <= index)
                                .saturating_sub(1);
                            let target = cell_width * run.positions[slot].1 as f32;
                            let origin = match cluster {
                                Some((cluster_index, x)) if cluster_index == index => x,
                                _ => {
                                    cluster = Some((index, original));
                                    original
                                }
                            };
                            glyph.position.x = target + original - origin;
                        }
                    }
                    *line = Arc::new(gpui::LineLayout {
                        font_size: line.font_size,
                        width: cell_width * run.columns as f32,
                        ascent: line.ascent,
                        descent: line.descent,
                        runs: shaped_runs,
                        len: line.len(),
                    });
                    (run.start, line)
                })
                .collect()
        })
        .collect()
}

fn paint_scrollbar(
    snapshot: &RenderSnapshot,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    color: Hsla,
) {
    let track_top = bounds.top() + px(6.);
    let track_height = (bounds.size.height - px(12.)).max(px(1.));
    let total = snapshot.rows + snapshot.scrollback_lines;
    let height = (track_height * (snapshot.rows as f32 / total as f32)).max(px(16.));
    let y = (track_height - height)
        * (1. - snapshot.display_offset as f32 / snapshot.scrollback_lines as f32);
    window.paint_quad(fill(
        Bounds::new(
            point(bounds.right() - px(6.), track_top + y),
            size(px(3.), height),
        ),
        color.opacity(0.42),
    ));
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let start = Composition::byte(&self.composition.text, range.start);
        let end = Composition::byte(&self.composition.text, range.end).max(start);
        *actual = Some(
            self.composition.text[..start].encode_utf16().count()
                ..self.composition.text[..end].encode_utf16().count(),
        );
        Some(self.composition.text[start..end].into())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.composition.selected.clone(),
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.composition.text.is_empty())
            .then_some(0..self.composition.text.encode_utf16().count())
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composition = Composition::default();
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let had_composition = !self.composition.text.is_empty();
        self.composition = Composition::default();
        if text.is_empty() {
            if had_composition {
                cx.notify();
            }
            return;
        }
        let payload = self
            .session
            .as_ref()
            .and_then(|s| s.prepare_text_input(text).ok())
            .unwrap_or_else(|| text.to_owned());
        let written = self.write_local(payload.as_bytes(), cx);
        if written && self.broadcast_active && self.is_active_tab {
            cx.emit(TerminalEvent::BroadcastText(text.to_owned()));
        }
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composition.replace(range, text, selected);
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.cursor_bounds.or(self.bounds)
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.composition.selected.end)
    }
}

impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let input_entity = entity.clone();
        let t = self.theme;
        let status = match self.state {
            SessionState::Running => None,
            SessionState::Exited(code) => Some(format!(
                "进程已退出 (code {})",
                code.map(|c| c.to_string()).unwrap_or_else(|| "-".into())
            )),
        };
        let has_selection = self
            .session
            .as_ref()
            .and_then(|s| s.selected_text())
            .is_some_and(|s| !s.is_empty());
        let selected_find_query = self
            .session
            .as_ref()
            .and_then(|session| session.selected_text())
            .and_then(|text| selection_find_query(&text));
        let menu = self.menu.map(|position| {
            let sky: Hsla = gpui::rgb(0x38bdf8).into();
            let folder_tint = crate::ui::icons::default_folder_color(t.is_dark);
            let cyan: Hsla = gpui::rgb(0x22d3ee).into();
            let violet: Hsla = gpui::rgb(0xa78bfa).into();

            let mut entries = div()
                .id("terminal-context-menu")
                .w(px(236.))
                .p(px(5.))
                .bg(t.surface)
                .border_1()
                .border_color(t.border_strong)
                .rounded(px(11.))
                .shadow_lg()
                .occlude()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.menu = None;
                    cx.notify();
                }));

            let is_herdr = self.request.herdr_address.is_some();
            let mut items: Vec<(&str, &str, &str, Icon, Hsla, bool)> = vec![
                (
                    "copy",
                    "复制",
                    "Ctrl+Shift+C",
                    Icon::Copy,
                    if has_selection { t.accent } else { t.muted },
                    false,
                ),
                ("paste", "粘贴", "Ctrl+Shift+V", Icon::Clipboard, t.green, false),
                ("select-all", "全选输出", "", Icon::SelectAll, cyan, false),
                ("find", "查找终端输出", "Ctrl+Shift+F", Icon::Search, sky, true),
                ("export-log", "导出终端输出", "", Icon::FileText, sky, false),
                ("timeline", "实时时间轴", "", Icon::Timeline, violet, false),
                ("clear", "清屏", "", Icon::Trash, t.muted, false),
                ("reset-terminal", "重置终端状态", "", Icon::RotateCw, cyan, false),
                (
                    "split-right",
                    "向右分屏",
                    "Ctrl+Shift+D",
                    Icon::SplitHorizontal,
                    t.accent,
                    true,
                ),
                (
                    "split-down",
                    "向下分屏",
                    "Ctrl+Shift+E",
                    Icon::SplitVertical,
                    t.accent,
                    false,
                ),
                (
                    "explorer",
                    "打开当前目录",
                    "",
                    Icon::FolderSearch,
                    folder_tint,
                    false,
                ),
                ("external", "在外部终端打开", "", Icon::ExternalLink, sky, false),
                (
                    "restart",
                    if is_herdr {
                        "重新连接 Herdr 视图"
                    } else {
                        "重新启动终端"
                    },
                    "",
                    Icon::RotateCw,
                    t.muted,
                    true,
                ),
                (
                    "close",
                    if is_herdr {
                        "断开视图（后台保活）"
                    } else {
                        "关闭当前标签"
                    },
                    "Ctrl+Shift+W",
                    Icon::X,
                    if is_herdr { t.muted } else { t.danger },
                    false,
                ),
            ];
            if is_herdr {
                items.push((
                    "herdr-kill",
                    "终止 Herdr 进程 (hc kill)",
                    "",
                    Icon::Trash,
                    t.danger,
                    false,
                ));
            }
            if self.broadcast_available {
                items.push((
                    "broadcast-input",
                    if self.broadcast_active {
                        "关闭同步输入"
                    } else {
                        "同步输入到所有分屏"
                    },
                    "Ctrl+Shift+I",
                    Icon::Keyboard,
                    gpui::rgb(0xf59e0b).into(),
                    true,
                ));
            }

            for (command, label, shortcut, mark, tint, divider_before) in items {
                let danger = command == "herdr-kill" || (command == "close" && !is_herdr);
                let row = button(
                    format!("terminal-menu-{command}"),
                    "",
                    if danger {
                        ButtonStyle::Danger
                    } else {
                        ButtonStyle::Ghost
                    },
                    t,
                )
                .w_full()
                .h(px(28.))
                .px(px(8.))
                .gap(px(9.))
                .rounded(px(7.))
                .justify_between()
                .text_color(if danger { t.danger } else { t.text_secondary })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .child(icon(mark, 13.5, tint))
                        .child(crate::i18n::tr(label)),
                )
                .when(!shortcut.is_empty(), |s| {
                    s.child(
                        div()
                            .text_size(px(10.))
                            .text_color(t.muted.opacity(0.8))
                            .child(shortcut),
                    )
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.menu = None;
                    match command {
                        "copy" => {
                            this.copy(cx);
                            cx.emit(TerminalEvent::Copied);
                        }
                        "paste" => this.paste(cx),
                        "select-all" => this.select_all(cx),
                        "clear" => this.clear_scrollback(cx),
                        "reset-terminal" => this.reset_terminal(cx),
                        "export-log" => this.export_log(cx),
                        _ => cx.emit(TerminalEvent::Command(command)),
                    }
                    cx.notify();
                }));

                entries = entries.child(
                    div()
                        .when(divider_before, |s| {
                            s.pt(px(4.))
                                .mt(px(4.))
                                .border_t_1()
                                .border_color(t.border_subtle)
                        })
                        .child(row),
                );
                if command == "paste"
                    && let Some(query) = selected_find_query.as_ref()
                {
                    let preview_chars: Vec<_> = query.chars().take(32).collect();
                    let mut preview: String = preview_chars.iter().collect();
                    if query.chars().count() > preview_chars.len() {
                        preview.push('…');
                    }
                    let find_query = query.clone();
                    entries = entries.child(
                        button(
                            "terminal-menu-find-selection",
                            "",
                            ButtonStyle::Ghost,
                            t,
                        )
                        .w_full()
                        .h(px(28.))
                        .px(px(8.))
                        .gap(px(7.))
                        .rounded(px(7.))
                        .text_color(t.text_secondary)
                        .child(icon(Icon::Search, 13.5, sky))
                        .child(crate::i18n::tr("查找选中内容"))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_size(px(10.))
                                .text_color(t.muted)
                                .child(preview),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.menu = None;
                            cx.emit(TerminalEvent::FindText(find_query.clone()));
                        })),
                    );
                }
            }
            deferred(
                anchored()
                    .position(position)
                    .snap_to_window()
                    .child(entries),
            )
            .with_priority(2)
            .into_any_element()
        });
        div()
            .id("terminal")
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .key_context("Terminal")
            .track_focus(&self.focus)
            .cursor(if self.hovered_link.is_some() {
                CursorStyle::PointingHand
            } else {
                CursorStyle::IBeam
            })
            .overflow_hidden()
            .on_action(cx.listener(Self::send_key))
            .on_action(cx.listener(Self::select_all_action))
            .on_action(cx.listener(Self::clear_scrollback_action))
            .on_action(cx.listener(|this, _: &Copy, _, cx| {
                if this.copy(cx) {
                    cx.emit(TerminalEvent::Copied);
                }
            }))
            .on_action(cx.listener(|this, _: &Paste, _, cx| this.paste(cx)))
            .drag_over::<gpui::ExternalPaths>(move |s, _, _, _| {
                s.border_2().border_color(t.accent)
            })
            .on_drop(cx.listener(|this, external: &gpui::ExternalPaths, window, cx| {
                window.focus(&this.focus);
                cx.emit(TerminalEvent::Focused);
                this.paste_external_paths(external.paths(), cx);
            }))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                let key = &event.keystroke;
                if key.modifiers.alt && !key.modifiers.control {
                    if !key.modifiers.shift && key.key.eq_ignore_ascii_case("v") {
                        if this.paste_image_only(cx) {
                            cx.stop_propagation();
                            return;
                        }
                    }
                    if let Some(text) = key.key_char.as_ref().filter(|s| !s.is_empty()) {
                        this.write(format!("\x1b{text}").as_bytes(), cx);
                        cx.stop_propagation();
                    } else if key.key.len() == 1 && key.key.is_ascii() {
                        let ch = if key.modifiers.shift {
                            key.key.to_ascii_uppercase()
                        } else {
                            key.key.clone()
                        };
                        this.write(format!("\x1b{ch}").as_bytes(), cx);
                        cx.stop_propagation();
                    }
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    window.focus(&this.focus);
                    cx.emit(TerminalEvent::Focused);
                    this.menu = None;
                    this.pending_click_cursor = None;
                    this.cursor_move_seq = this.cursor_move_seq.wrapping_add(1);
                    if !this.mouse(event.position, 0, false, event.modifiers) {
                        let cell = this.cell(event.position);
                        if event.modifiers.shift && event.click_count == 1
                            && let Some(anchor) = this.selection_anchor
                            && let Some(session) = &this.session
                        {
                            let _ = session.select_cells(anchor, cell);
                            this.selecting = Some(anchor);
                            if this.copy_on_select && this.copy(cx) {
                                cx.emit(TerminalEvent::Copied);
                            }
                            cx.stop_propagation();
                            cx.notify();
                            return;
                        }
                        if this.click_move_cursor != "off"
                            && event.modifiers.alt
                            && !event.modifiers.control
                            && !event.modifiers.shift
                            && event.click_count == 1
                            && this.move_cursor_to_click(cell, cx)
                        {
                            this.selecting = None;
                            cx.stop_propagation();
                            cx.notify();
                            return;
                        }
                        if event.modifiers.control {
                            if let Some((target, _, _)) = this.detect_link_at(cell) {
                                if let Some(path) = target.strip_prefix("__clideck_preview__") {
                                    cx.emit(TerminalEvent::PreviewFile {
                                        path: PathBuf::from(path),
                                        session_seq: this.added_files.iter().find(|entry| entry.path == Path::new(path)).map(|entry| entry.seq),
                                    });
                                } else if let Some(path) = this.previewable_link_target(&target) {
                                    let session_seq = this
                                        .added_files
                                        .iter()
                                        .find(|entry| entry.path == path)
                                        .map(|entry| entry.seq);
                                    cx.emit(TerminalEvent::PreviewFile { path, session_seq });
                                } else if let Ok(msg) = this.open_link_target(&target) {
                                    cx.emit(TerminalEvent::LinkOpened(msg));
                                }
                                this.selecting = None;
                                cx.stop_propagation();
                                cx.notify();
                                return;
                            }
                        }
                        if let Some(session) = &this.session {
                            if event.click_count >= 3 {
                                let _ = session.select_line(cell.0);
                                this.selecting = None;
                                if this.copy_on_select
                                    && session
                                        .selected_text()
                                        .is_some_and(|s| !s.trim().is_empty())
                                {
                                    this.copy(cx);
                                    cx.emit(TerminalEvent::Copied);
                                }
                            } else if event.click_count == 2 {
                                let _ = session.select_word(cell.0, cell.1);
                                this.selecting = None;
                                if this.copy_on_select
                                    && session
                                        .selected_text()
                                        .is_some_and(|s| !s.trim().is_empty())
                                {
                                    this.copy(cx);
                                    cx.emit(TerminalEvent::Copied);
                                }
                            } else {
                                let _ = session.clear_selection();
                                this.selection_anchor = Some(cell);
                                this.selecting = Some(cell);
                                if this.click_move_cursor == "click"
                                    && !event.modifiers.control
                                    && !event.modifiers.shift
                                    && !event.modifiers.alt
                                {
                                    this.pending_click_cursor = Some(cell);
                                }
                            }
                        }
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if !event.dragging() {
                    this.selecting = None;
                }
                let next_hover = if event.modifiers.control && !event.dragging() {
                    let cell = this.cell(event.position);
                    this.detect_link_at(cell)
                        .map(|(_, start, span)| (cell.0, start, span))
                } else {
                    None
                };
                if this.hovered_link != next_hover {
                    this.hovered_link = next_hover;
                    cx.notify();
                }
                let modes = this.session.as_ref().map(|s| s.modes()).unwrap_or_default();
                if modes.mouse_motion || (modes.mouse_drag && event.pressed_button.is_some()) {
                    let button = match event.pressed_button {
                        Some(MouseButton::Left) => 32,
                        Some(MouseButton::Middle) => 33,
                        Some(MouseButton::Right) => 34,
                        _ => 35,
                    };
                    if this.mouse(event.position, button, false, event.modifiers) {
                        return;
                    }
                }
                if let Some(start) = this.selecting {
                    if let (Some(bounds), Some(session)) = (this.bounds, &this.session) {
                        if event.position.y < bounds.top() {
                            let _ = session.scroll_display(2);
                        } else if event.position.y > bounds.bottom() {
                            let _ = session.scroll_display(-2);
                        }
                        this.display_offset = session
                            .snapshot()
                            .map(|snapshot| snapshot.display_offset)
                            .unwrap_or(this.display_offset);
                    }
                    let end = this.cell(event.position);
                    if end != start {
                        this.pending_click_cursor = None;
                    }
                    if let Some(session) = &this.session {
                        let _ = session.select_cells(start, end);
                    }
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseUpEvent, _, cx| {
                    let mouse_handled = this.mouse(event.position, 0, true, event.modifiers);
                    let was_selecting = this.selecting.take().is_some();
                    let pending_click = this.pending_click_cursor.take();
                    let selected_text = this
                        .session
                        .as_ref()
                        .and_then(|s| s.selected_text())
                        .filter(|s| !s.is_empty());
                    if was_selecting && selected_text.is_some() {
                        if this.copy_on_select
                            && let Some(text) = selected_text
                        {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            cx.emit(TerminalEvent::Copied);
                        }
                    } else if !mouse_handled
                        && this.click_move_cursor == "click"
                        && let Some(click_cell) = pending_click
                        && this.cell(event.position) == click_cell
                    {
                        this.move_cursor_to_click(click_cell, cx);
                    }
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.pending_click_cursor = None;
                    let was_selecting = this.selecting.take().is_some();
                    if was_selecting && this.copy_on_select {
                        if let Some(text) = this
                            .session
                            .as_ref()
                            .and_then(|s| s.selected_text())
                            .filter(|s| !s.is_empty())
                        {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            cx.emit(TerminalEvent::Copied);
                        }
                    }
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    if !this.mouse(event.position, 1, false, event.modifiers) {
                        this.paste(cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, event: &gpui::MouseUpEvent, _, _| {
                    this.mouse(event.position, 1, true, event.modifiers);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    window.focus(&this.focus);
                    cx.emit(TerminalEvent::Focused);
                    let force_menu = event.modifiers.shift;
                    if !force_menu && this.mouse(event.position, 2, false, event.modifiers) {
                        cx.stop_propagation();
                        return;
                    }
                    if force_menu || this.right_click_action == "menu" {
                        this.menu = Some(event.position);
                    } else if this.right_click_action == "smart" {
                        let selected = this
                            .session
                            .as_ref()
                            .and_then(|s| s.selected_text())
                            .filter(|s| !s.is_empty());
                        if let Some(text) = selected {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            if let Some(session) = &this.session {
                                let _ = session.clear_selection();
                            }
                            cx.emit(TerminalEvent::Copied);
                        } else {
                            this.paste(cx);
                        }
                    } else {
                        // "paste": direct paste on right-click (Shift+RightClick still opens menu)
                        this.paste(cx);
                    }
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, event: &gpui::MouseUpEvent, _, _| {
                    this.mouse(event.position, 2, true, event.modifiers);
                }),
            )
            .on_scroll_wheel(cx.listener(|this, event: &gpui::ScrollWheelEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(this.metrics.height));
                this.wheel_remainder += f32::from(delta.y) / this.metrics.height;
                let lines = this.wheel_remainder.trunc() as i32;
                this.wheel_remainder -= lines as f32;
                if lines == 0 {
                    return;
                }
                if event.modifiers.control && !event.modifiers.alt {
                    cx.emit(TerminalEvent::Zoom(if lines > 0 { 1 } else { -1 }));
                    cx.stop_propagation();
                    return;
                }
                if this.mouse(
                    event.position,
                    if lines > 0 { 64 } else { 65 },
                    false,
                    event.modifiers,
                ) {
                    for _ in 1..lines.unsigned_abs().min(32) {
                        this.mouse(
                            event.position,
                            if lines > 0 { 64 } else { 65 },
                            false,
                            event.modifiers,
                        );
                    }
                } else if let Some(session) = &this.session {
                    let _ = session.scroll_display(lines * 3);
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        entity.update(cx, |this, cx| this.paint_grid(bounds, window, cx));
                        let focus = input_entity.read(cx).focus.clone();
                        if focus.is_focused(window) {
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, input_entity),
                                cx,
                            );
                        }
                    },
                )
                .size_full()
                .flex_1(),
            )
            .when_some(self.error.clone(), |s, error| {
                s.child(
                    div()
                        .px(px(10.))
                        .text_size(px(11.))
                        .text_color(t.danger)
                        .child(error),
                )
            })
            .when_some(status, |s, status| {
                s.child(
                    div()
                        .h(px(30.))
                        .flex_shrink_0()
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .bg(t.pane_header)
                        .border_t_1()
                        .border_color(t.border_subtle)
                        .text_size(px(10.))
                        .text_color(t.muted)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(status),
                        )
                        .child(
                            icon_button("restart-exited", Icon::RotateCw, "重新启动", t).on_click(
                                cx.listener(|_, _, _, cx| {
                                    cx.emit(TerminalEvent::Command("restart"))
                                }),
                            ),
                        )
                        .child(icon_button("close-exited", Icon::X, "关闭", t).on_click(
                            cx.listener(|_, _, _, cx| cx.emit(TerminalEvent::Command("close"))),
                        )),
                )
            })
            .when(self.display_offset > 0, |s| {
                s.child(
                    div()
                        .id("scroll-to-bottom")
                        .absolute()
                        .bottom(px(14.))
                        .right(px(16.))
                        .w(px(30.))
                        .h(px(30.))
                        .rounded_full()
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.border_strong)
                        .shadow_md()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|h| h.bg(t.surface_hover).border_color(t.accent))
                        .child(icon(Icon::ArrowDown, 13.5, t.accent))
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.scroll_to_bottom(cx);
                        })),
                )
            })
            .when_some(menu, |s, menu| s.child(menu))
    }

}

/// Match inline `[Image #1]` / `[#image1]` / `[image 1]` tokens on a terminal line back to `added_files`.
fn detect_added_file_in_cells(
    line_cells: &[(char, usize, usize)],
    column: usize,
    added_files: &[SessionAddedFile],
) -> Option<(PathBuf, usize, usize)> {
    if line_cells.is_empty() || added_files.is_empty() {
        return None;
    }
    let lower: Vec<char> = line_cells
        .iter()
        .map(|(ch, _, _)| ch.to_ascii_lowercase())
        .collect();
    let selected_index = line_cells.iter().position(|(_, column_start, width)| {
        column >= *column_start && column < *column_start + *width
    })?;
    let mut cursor = 0;
    while let Some(offset) = lower[cursor..].iter().position(|ch| *ch == '[') {
        let start = cursor + offset;
        let Some(rel_close) = lower[start + 1..]
            .iter()
            .take_while(|ch| **ch != '[')
            .position(|ch| *ch == ']')
        else {
            cursor = start + 1;
            continue;
        };
        let close = start + 1 + rel_close;
        let token: String = lower[start..=close].iter().collect();
        let digits = token
            .strip_prefix("[image #")
            .or_else(|| token.strip_prefix("[#image "))
            .or_else(|| token.strip_prefix("[#image"))
            .or_else(|| token.strip_prefix("[image "))
            .and_then(|value| value.strip_suffix(']'))
            .map(str::trim);
        if let Some(number) = digits.and_then(|value| value.parse::<usize>().ok())
            && selected_index >= start
            && selected_index <= close
        {
            let entry = added_files
                .iter()
                .find(|entry| entry.seq == number)
                .or_else(|| {
                    added_files
                        .iter()
                        .filter(|entry| entry.is_image)
                        .nth(number.saturating_sub(1))
                })?;
            if entry.path.exists() {
                let start_col = line_cells[start].1;
                let end_cell = line_cells[close];
                let span = end_cell.1.saturating_add(end_cell.2).saturating_sub(start_col);
                return Some((entry.path.clone(), start_col, span));
            }
        }
        cursor = close + 1;
    }
    None
}

/// Detect a clickable `http(s)://` URL or existing local file/directory path under `col`.
fn detect_link_in_line(
    cells: &[(char, usize, usize)],
    col: usize,
    cwd: Option<&std::path::Path>,
) -> Option<(String, usize, usize)> {
    if cells.is_empty() {
        return None;
    }
    let idx = cells
        .iter()
        .position(|&(_, c, span)| col >= c && col < c + span)?;
    if cells[idx].0.is_whitespace() {
        return None;
    }
    let is_sep = |ch: char| {
        ch.is_whitespace() || matches!(ch, '"' | '\'' | '`' | '<' | '>' | '[' | ']' | '{' | '}' | '(' | ')')
    };
    if is_sep(cells[idx].0) {
        return None;
    }
    let mut start = idx;
    while start > 0 && !is_sep(cells[start - 1].0) {
        start -= 1;
    }
    let mut end = idx + 1;
    while end < cells.len() && !is_sep(cells[end].0) {
        end += 1;
    }
    let mut raw: String = cells[start..end].iter().map(|(ch, _, _)| *ch).collect();
    while raw.ends_with(['.', ',', ';', ':']) && !raw.ends_with(":\\") && !raw.ends_with(":/") {
        raw.pop();
        end = end.saturating_sub(1);
    }
    if raw.is_empty() || end <= start {
        return None;
    }
    let start_col = cells[start].1;
    let last = cells[end - 1];
    let span = (last.1 + last.2).saturating_sub(start_col).max(1);

    if raw.starts_with("https://") || raw.starts_with("http://") {
        return Some((raw, start_col, span));
    }

    // Strip trailing `:line` or `:line:col` suffix for file paths.
    let stripped = strip_line_col_suffix(&raw);
    let candidate = std::path::PathBuf::from(stripped);
    if candidate.is_absolute() && candidate.exists() {
        return Some((candidate.to_string_lossy().into_owned(), start_col, span));
    }
    if let Some(base) = cwd {
        if stripped.contains(['/', '\\']) || stripped.contains('.') {
            let joined = base.join(stripped);
            if joined.exists() {
                return Some((joined.to_string_lossy().into_owned(), start_col, span));
            }
        }
    }
    None
}

fn strip_line_col_suffix(raw: &str) -> &str {
    // Preserve Windows drive letter prefix like `C:\` or `E:/`
    let search_from = if raw.len() >= 2 && raw.as_bytes()[1] == b':' {
        2
    } else {
        0
    };
    if let Some(pos) = raw[search_from..].find(':') {
        let split = search_from + pos;
        let tail = &raw[split + 1..];
        if !tail.is_empty()
            && tail
                .split(':')
                .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
        {
            return &raw[..split];
        }
    }
    raw
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_text_search_uses_one_trimmed_line_and_preserves_internal_spacing() {
        assert_eq!(selection_find_query(" \r\n  中文  “text” \r\nsecond"), Some("中文  “text”".into()));
        assert_eq!(selection_find_query(" \t\r\n "), None);
    }

    #[test]
    fn terminal_log_timestamp_uses_sortable_filename_safe_calendar_fields() {
        assert_eq!(log_timestamp_from_unix_seconds(0), "19700101-000000");
        assert_eq!(log_timestamp_from_unix_seconds(951_782_400), "20000229-000000");
    }

    #[test]
    fn pty_bounds_reject_minimized_tiny_and_invalid_layouts() {
        assert!(!should_sync_pty_bounds(0., 0.));
        assert!(!should_sync_pty_bounds(80., 40.));
        assert!(!should_sync_pty_bounds(640., 59.));
        assert!(!should_sync_pty_bounds(119., 400.));
        assert!(!should_sync_pty_bounds(f32::NAN, 400.));
        assert!(!should_sync_pty_bounds(640., f32::INFINITY));
        assert!(should_sync_pty_bounds(120., 60.));
        assert!(should_sync_pty_bounds(640., 400.));
    }

    #[test]
    fn terminal_resize_debounce_prioritizes_drag_release_then_herdr() {
        assert_eq!(resize_debounce_ms(true, true), 20);
        assert_eq!(resize_debounce_ms(true, false), 20);
        assert_eq!(resize_debounce_ms(false, true), 200);
        assert_eq!(resize_debounce_ms(false, false), 110);
    }

    #[test]
    fn large_width_redraw_verification_is_limited_to_herdr_and_agy() {
        assert!(should_verify_width_redraw(95, 195, true, false));
        assert!(!should_verify_width_redraw(95, 114, true, false));
        assert!(should_verify_width_redraw(20, 45, false, true));
        assert!(!should_verify_width_redraw(5, 24, false, true));
        assert!(should_verify_width_redraw(100, 124, true, false));
        assert!(!should_verify_width_redraw(100, 123, true, false));
        assert!(!should_verify_width_redraw(195, 95, false, true));
        assert!(!should_verify_width_redraw(95, 71, false, true));
        assert!(!should_verify_width_redraw(80, 140, false, false));
    }

    fn snapshot_with_lines(lines: &[&str]) -> RenderSnapshot {
        let columns = lines.iter().map(|line| line.chars().count()).max().unwrap_or(0);
        let cells = lines
            .iter()
            .map(|line| {
                let mut row: Vec<_> = line
                    .chars()
                    .map(|character| CellSnapshot {
                        character,
                        combining: Vec::new(),
                        wide: false,
                        foreground: None,
                        background: None,
                        fg_ansi: None,
                        bg_ansi: None,
                        wide_char_spacer: false,
                        bold: false,
                        italic: false,
                        underline: false,
                        inverse: false,
                    })
                    .collect();
                row.resize_with(columns, || CellSnapshot {
                    character: ' ',
                    combining: Vec::new(),
                    wide: false,
                    foreground: None,
                    background: None,
                    fg_ansi: None,
                    bg_ansi: None,
                    wide_char_spacer: false,
                    bold: false,
                    italic: false,
                    underline: false,
                    inverse: false,
                });
                row
            })
            .collect::<Vec<_>>();
        RenderSnapshot {
            columns,
            rows: cells.len(),
            cells,
            cursor: cm_terminal::CursorSnapshot {
                column: 0,
                line: 0,
                shape: cm_terminal::session::CursorShape::Block,
                visible: false,
            },
            title: None,
            alternate_screen: false,
            display_offset: 0,
            scrollback_lines: 0,
            selection: None,
            selection_range: None,
        }
    }

    #[test]
    fn resize_frame_hold_waits_for_redraw_but_releases_on_content_or_timeout() {
        let held = snapshot_with_lines(&["header", "body", "details", "footer"]);
        let short = snapshot_with_lines(&["footer", ""]);
        let redrawn = snapshot_with_lines(&["header", "body", "details"]);
        assert_eq!(count_non_empty_rows(&held), 4);
        assert_eq!(count_non_empty_rows(&short), 1);
        assert_eq!(count_non_empty_rows(&redrawn), 3);

        assert!(should_hold_resize_frame(4, 1, true));
        assert!(should_hold_resize_frame(4, 2, true));
        assert!(!should_hold_resize_frame(4, 3, true));
        assert!(!should_hold_resize_frame(4, 1, false));
        assert!(!should_hold_resize_frame(2, 1, true));
        assert!(should_hold_resize_frame(10, 4, true));
        assert!(!should_hold_resize_frame(10, 5, true));
        assert!(!should_hold_resize_frame(10, 4, false));
    }

    #[test]
    fn resize_hold_state_machine_passes_through_then_freezes_and_releases() {
        // Plain shell (hold_initial_reflow = false): passes through immediately, freezes only on blank.
        let mut entered_blank = false;
        assert_eq!(
            advance_resize_hold(&mut entered_blank, false, 10, 8, true, true),
            ResizeHoldAction::PassThroughKeepArmed
        );
        assert!(!entered_blank);
        assert_eq!(
            advance_resize_hold(&mut entered_blank, false, 10, 4, true, true),
            ResizeHoldAction::HoldFrozen
        );
        assert!(entered_blank);
        assert_eq!(
            advance_resize_hold(&mut entered_blank, false, 10, 8, true, true),
            ResizeHoldAction::Release
        );
    }

    #[test]
    fn resize_hold_tui_hides_conpty_reflow_until_clear_redraw_or_settle() {
        // TUI that clears & redraws (e.g. agy): freezes across ConPTY's immediate garbled reflow
        // dump, stays frozen during ED2(2J) blank, and releases atomically on the clean redraw.
        let mut entered_blank = false;
        assert_eq!(
            advance_resize_hold(&mut entered_blank, true, 12, 16, true, true),
            ResizeHoldAction::HoldFrozen
        );
        assert!(!entered_blank);
        assert_eq!(
            advance_resize_hold(&mut entered_blank, true, 12, 0, true, true),
            ResizeHoldAction::HoldFrozen
        );
        assert!(entered_blank);
        assert_eq!(
            advance_resize_hold(&mut entered_blank, true, 12, 12, true, true),
            ResizeHoldAction::Release
        );

        // TUI that redraws in-place without clearing (e.g. codex): freezes during settle window,
        // then releases cleanly once settle_deadline passes.
        let mut in_place_blank = false;
        assert_eq!(
            advance_resize_hold(&mut in_place_blank, true, 12, 12, true, true),
            ResizeHoldAction::HoldFrozen
        );
        assert_eq!(
            advance_resize_hold(&mut in_place_blank, true, 12, 12, false, true),
            ResizeHoldAction::Release
        );
    }

    #[test]
    fn resize_hold_state_machine_releases_when_deadline_expires() {
        let mut entered_blank = false;
        assert_eq!(
            advance_resize_hold(&mut entered_blank, true, 10, 4, false, false),
            ResizeHoldAction::Release
        );
        assert!(!entered_blank);
    }

    #[test]
    fn composition_surrogate_ranges_and_replacement_never_split_utf8() {
        let mut c = Composition::default();
        c.replace(None, "ni😀", Some(1..4));
        c.replace(Some(2..4), "好", Some(1..1));
        assert_eq!(c.text, "ni好");
        assert_eq!(c.selected, 3..3);
        c.replace(None, "你好", None);
        assert_eq!(c.text, "你好");
        assert_eq!(Composition::byte("😀中", 1), 0);
    }
    #[test]
    fn text_batch_keeps_cjk_two_columns_and_combining_clusters_in_one_run() {
        let cell = |ch| CellSnapshot {
            character: ch,
            combining: vec![],
            wide: false,
            foreground: None,
            background: None,
            fg_ansi: None,
            bg_ansi: None,
            wide_char_spacer: false,
            bold: false,
            italic: false,
            underline: false,
            inverse: false,
        };
        let mut chinese = cell('中');
        chinese.wide = true;
        let mut spacer = cell(' ');
        spacer.wide_char_spacer = true;
        let mut accent = cell('e');
        accent.combining.push('\u{301}');
        let runs = text_runs(&[cell('a'), chinese, spacer, accent]);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "a中e\u{301}");
        assert_eq!(runs[0].columns, 4);
        assert_eq!(runs[0].positions, [(0, 0), (1, 1), (4, 3)]);
    }

    #[test]
    fn detect_link_in_line_matches_urls_and_paths_with_line_numbers() {
        let to_cells = |s: &str| -> Vec<(char, usize, usize)> {
            s.chars().enumerate().map(|(i, c)| (c, i, 1)).collect()
        };
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .unwrap();

        let url_line = to_cells("See https://github.com/openai/codex, thanks.");
        let (target, _, _) = detect_link_in_line(&url_line, 10, Some(root)).unwrap();
        assert_eq!(target, "https://github.com/openai/codex");

        let cargo_toml = root.join("Cargo.toml");
        let win_str = format!("error at {}:12:4 here", cargo_toml.display());
        let win_line = to_cells(&win_str);
        let (target, _, _) = detect_link_in_line(&win_line, 15, Some(root)).unwrap();
        assert_eq!(target, cargo_toml.to_string_lossy());

        let rel_line = to_cells("check crates/cm-app/src/main.rs:88 now");
        let (target, _, _) = detect_link_in_line(&rel_line, 12, Some(root)).unwrap();
        assert_eq!(
            std::path::PathBuf::from(target),
            root.join("crates/cm-app/src/main.rs")
        );

        assert!(detect_link_in_line(&url_line, 1, Some(root)).is_none());
    }

    #[test]
    fn detect_added_file_matches_codex_and_claude_image_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let img1 = dir.path().join("clip-1.png");
        let img2 = dir.path().join("clip-2.png");
        std::fs::write(&img1, b"png1").unwrap();
        std::fs::write(&img2, b"png2").unwrap();
        let added = vec![
            SessionAddedFile {
                seq: 1,
                path: img1.clone(),
                is_image: true,
                dimensions: Some((800, 600)),
                size_bytes: 4,
                time_label: "18:00:00".into(),
            },
            SessionAddedFile {
                seq: 2,
                path: img2.clone(),
                is_image: true,
                dimensions: Some((1024, 768)),
                size_bytes: 4,
                time_label: "18:01:00".into(),
            },
        ];
        let to_cells = |s: &str| -> Vec<(char, usize, usize)> {
            s.chars().enumerate().map(|(i, c)| (c, i, 1)).collect()
        };
        let line = to_cells("prefix [unclosed and [Image #1] plus [#image2] end");
        let (matched1, start1, span1) = detect_added_file_in_cells(&line, 24, &added).unwrap();
        assert_eq!(matched1, img1);
        assert_eq!((start1, span1), (21, 10));

        let (matched2, start2, span2) = detect_added_file_in_cells(&line, 40, &added).unwrap();
        assert_eq!(matched2, img2);
        assert_eq!((start2, span2), (37, 9));

        assert!(detect_added_file_in_cells(&line, 8, &added).is_none());
    }

    #[test]
    fn alt_click_cursor_steps_count_cjk_wide_chars_as_single_step() {
        // "> 你好ab" -> '>'@0(1), ' '@1(1), '你'@2(2), '好'@4(2), 'a'@6(1), 'b'@7(1)
        let cells = vec![
            ('>', 0, 1),
            (' ', 1, 1),
            ('你', 2, 2),
            ('好', 4, 2),
            ('a', 6, 1),
            ('b', 7, 1),
        ];
        // Cursor at col 8 (after 'b'), click at col 2 ('你'): 4 chars ('你','好','a','b') -> -4 steps
        assert_eq!(count_cursor_steps(&cells, 8, 2), -4);
        // Cursor at col 2 ('你'), click at col 6 ('a'): 2 CJK chars -> +2 steps
        assert_eq!(count_cursor_steps(&cells, 2, 6), 2);
        // Click right half of '你' (col 3) from col 8 -> snaps cleanly to '你' (col 2) -> -4 steps
        assert_eq!(count_cursor_steps(&cells, 8, 3), -4);
        assert_eq!(count_cursor_steps(&cells, 6, 6), 0);
    }

    fn make_line_info(
        line: i32,
        columns: usize,
        text: &str,
        wrapped_to_next: bool,
        dominant_bg: Option<cm_terminal::ColorSnapshot>,
    ) -> CursorLineInfo {
        let mut cells = Vec::with_capacity(columns);
        let mut col = 0usize;
        for ch in text.chars() {
            let span = if ch.is_ascii() || is_box_rule_char(ch) || is_box_vertical_left(ch) || matches!(ch, '❯' | '›' | '»' | 'λ' | '→' | '▸') {
                1
            } else {
                2
            };
            if col + span > columns {
                break;
            }
            cells.push((ch, col, span));
            col += span;
        }
        while col < columns {
            cells.push((' ', col, 1));
            col += 1;
        }
        CursorLineInfo {
            line,
            columns,
            cells,
            wrapped_to_next,
            dominant_bg,
        }
    }

    #[test]
    fn cross_line_detects_horizontal_rule_tui_box_and_counts_wrapped_cjk_and_newlines() {
        // Antigravity CLI / Claude Code style: 40-col box between horizontal rules
        let rule = "─".repeat(40);
        // Row 10: "> " (2) + 19 CJK chars (38) = 40 cols (fills right edge!)
        let row10 = "> 我想测试一下在输入框里面输入很长很长的";
        // Row 11: "  " (2) + 19 CJK chars (38) = 40 cols (fills right edge!)
        let row11 = "  一段中文文字跨行之后鼠标点击第一行能不";
        // Row 12: "  " (2) + 7 CJK chars (14) = col 16
        let row12 = "  能准确移动过去";
        let lines = vec![
            make_line_info(8, 40, "AI reply output above box", false, None),
            make_line_info(9, 40, &rule, false, None),
            make_line_info(10, 40, row10, false, None),
            make_line_info(11, 40, row11, false, None),
            make_line_info(12, 40, row12, false, None),
            make_line_info(13, 40, &rule, false, None),
            make_line_info(14, 40, "? for shortcuts", false, None),
        ];

        let region = detect_input_region(&lines, 12).expect("rule-sandwiched box detected");
        assert!(region.is_tui_box);
        assert_eq!((region.top_line, region.bottom_line), (10, 12));
        // Clicking chat output (row 8) or status bar (row 14) is strictly outside region
        assert!(8 < region.top_line && 14 > region.bottom_line);
        // Cursor at end of row 12 (col 16) -> click row 10 col 10 ('试' is index 4 after "> "):
        // Row 10 remaining: 19 - 4 = 15 chars, gap=0; Row 11: 19 chars, gap=0; Row 12: 7 chars -> -41!
        assert_eq!(count_cross_line_steps(&lines, &region, (12, 16), (10, 10)), -41);
        // Reverse direction from row 10 col 10 -> row 12 col 16 -> +41!
        assert_eq!(count_cross_line_steps(&lines, &region, (10, 10), (12, 16)), 41);

        // Hard newline (Shift+Enter) short lines: "> hello\n  world"
        let multi = vec![
            make_line_info(9, 40, &rule, false, None),
            make_line_info(10, 40, "> hello", false, None),
            make_line_info(11, 40, "  world", false, None),
            make_line_info(12, 40, &rule, false, None),
        ];
        let mreg = detect_input_region(&multi, 11).unwrap();
        // (11, 7) after 'd' -> (10, 4) on first 'l': 5 ("world") + 1 (\n) + 3 ("llo") = -9
        assert_eq!(count_cross_line_steps(&multi, &mreg, (11, 7), (10, 4)), -9);
        assert_eq!(count_cross_line_steps(&multi, &mreg, (10, 4), (11, 5)), 7);
    }

    #[test]
    fn cross_line_detects_codex_shaded_box_and_rejects_uniform_fullscreen_bg() {
        let box_bg = Some(cm_terminal::ColorSnapshot { r: 34, g: 40, b: 49 });
        let lines = vec![
            make_line_info(18, 50, "Assistant summary line", false, None),
            make_line_info(19, 50, "› first line of prompt", false, box_bg),
            make_line_info(20, 50, "  second line here", false, box_bg),
            make_line_info(21, 50, "gpt-5.4 · E:\\Dev", false, None),
        ];
        let region = detect_input_region(&lines, 20).expect("shaded box detected");
        assert!(region.is_tui_box);
        assert_eq!((region.top_line, region.bottom_line), (19, 20));
        assert_eq!(region.row(19).unwrap().left_col, 2);
        assert_eq!(region.row(20).unwrap().left_col, 2);
        // (20, 18) after 'e' -> (19, 8) on 'l' of "line": 16 + 1 + 14 = -31
        assert_eq!(count_cross_line_steps(&lines, &region, (20, 18), (19, 8)), -31);

        // Uniform fullscreen background with no top transition MUST be rejected
        let uniform = vec![
            make_line_info(0, 50, "line 0", false, box_bg),
            make_line_info(1, 50, "line 1", false, box_bg),
            make_line_info(2, 50, "line 2", false, box_bg),
        ];
        assert!(detect_input_region(&uniform, 1).is_none());
    }

    #[test]
    fn cross_line_detects_box_drawn_frame_and_shell_soft_wrap_without_crossing_output() {
        // 1. Box-drawn frame: `╭──╮` / `│ > ... │` / `╰──╯`
        let boxed = vec![
            make_line_info(4, 30, "╭────────────────────────────╮", false, None),
            make_line_info(5, 30, "│ > alpha                    │", false, None),
            make_line_info(6, 30, "│   beta                     │", false, None),
            make_line_info(7, 30, "╰────────────────────────────╯", false, None),
        ];
        let breg = detect_input_region(&boxed, 6).expect("framed box detected");
        assert_eq!((breg.top_line, breg.bottom_line), (5, 6));
        assert_eq!(breg.row(5).unwrap().left_col, 4);
        assert_eq!(breg.row(6).unwrap().left_col, 4);
        // (6, 8) after "beta" -> (5, 4) at 'a' of "alpha": 4 + 1 + 5 = -10
        assert_eq!(count_cross_line_steps(&boxed, &breg, (6, 8), (5, 4)), -10);

        // 2. Bare PowerShell soft-wrapped command with output & ASCII table dashes above
        let shell = vec![
            make_line_info(0, 30, "Name      Length", false, None),
            make_line_info(1, 30, "----      ------", false, None),
            make_line_info(2, 30, "file.txt  1234", false, None),
            make_line_info(3, 30, "PS E:\\> echo aaaaaaaaaaaaaaaaa", true, None),
            make_line_info(4, 30, "bbbbbb", false, None),
        ];
        let sreg = detect_input_region(&shell, 4).expect("wrapped shell prompt detected");
        assert!(!sreg.is_tui_box);
        // MUST stop at row 3 ("PS E:\> ") and NEVER include rows 0..2 output
        assert_eq!((sreg.top_line, sreg.bottom_line), (3, 4));
        assert_eq!(sreg.row(3).unwrap().left_col, 8);
        assert_eq!(sreg.row(4).unwrap().left_col, 0);
        // Row 3 has 22 chars after "PS E:\> " ("echo " + 17 'a's, cols 8..30), wrapped_to_next=true (gap=0)
        // Row 4 has 6 'b's (cols 0..6). Cursor at (4, 6) -> click (3, 13) (first 'a'): 6 + 0 + 17 = -23!
        assert_eq!(count_cross_line_steps(&shell, &sreg, (4, 6), (3, 13)), -23);

        // 3. PSReadLine multiline continuation (`>> `)
        let ps_multi = vec![
            make_line_info(1, 40, "previous output", false, None),
            make_line_info(2, 40, "PS E:\\> echo 'hi'", false, None),
            make_line_info(3, 40, ">> echo 'world'", false, None),
        ];
        let pmreg = detect_input_region(&ps_multi, 3).expect("PSReadLine continuation detected");
        assert_eq!((pmreg.top_line, pmreg.bottom_line), (2, 3));
        assert_eq!(pmreg.row(3).unwrap().left_col, 3);

        // 4. Vertical-first jump applies ONLY inside verified TUI boxes, NEVER in bare shells
        assert_eq!(bounded_tui_vertical_jump(&breg, 6, 5), Some(-1));
        assert_eq!(bounded_tui_vertical_jump(&breg, 5, 6), Some(1));
        assert_eq!(bounded_tui_vertical_jump(&breg, 6, 4), None); // above top border
        assert_eq!(bounded_tui_vertical_jump(&sreg, 4, 3), None); // bare shell must stay Left/Right
        assert_eq!(bounded_tui_vertical_jump(&pmreg, 3, 2), None); // bare shell must stay Left/Right
    }
}

fn snap_col_to_char_start(cells: &[(char, usize, usize)], col: usize) -> usize {
    for &(_, start, span) in cells {
        if span > 1 && col > start && col < start + span {
            return start;
        }
    }
    col
}

fn count_cursor_steps(cells: &[(char, usize, usize)], from_col: usize, to_col: usize) -> isize {
    if from_col == to_col {
        return 0;
    }
    let from = snap_col_to_char_start(cells, from_col);
    let to = snap_col_to_char_start(cells, to_col);
    if from == to {
        return 0;
    }
    let (lo, hi, sign) = if to > from {
        (from, to, 1_isize)
    } else {
        (to, from, -1_isize)
    };
    let count = cells
        .iter()
        .filter(|&&(_, start, _)| start >= lo && start < hi)
        .count();
    let steps = if count > 0 { count } else { hi - lo };
    sign * (steps as isize)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CursorMovePhase {
    VerticalJump { settle_polls: u8 },
    HorizontalSettle { last_delta_abs: usize, settle_polls: u8 },
}

/// Returns the strictly bounded vertical row delta (`Up`/`Down` arrow count) when jumping
/// across rows inside a verified TUI multi-line input box. Returns `None` for bare shells
/// (where `Up`/`Down` recalls command history) or out-of-bounds targets.
fn bounded_tui_vertical_jump(
    region: &InputRegion,
    cursor_line: i32,
    target_line: i32,
) -> Option<i32> {
    if !region.is_tui_box
        || cursor_line == target_line
        || cursor_line < region.top_line
        || cursor_line > region.bottom_line
        || target_line < region.top_line
        || target_line > region.bottom_line
    {
        return None;
    }
    Some(target_line - cursor_line)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct InputRowBounds {
    line: i32,
    left_col: usize,
    right_col: usize,
    inner_right: usize,
    wrapped_to_next: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct InputRegion {
    top_line: i32,
    bottom_line: i32,
    is_tui_box: bool,
    rows: Vec<InputRowBounds>,
}

impl InputRegion {
    fn row(&self, line: i32) -> Option<&InputRowBounds> {
        self.rows.iter().find(|row| row.line == line)
    }
}

fn is_box_horizontal_char(ch: char) -> bool {
    matches!(
        ch,
        '─' | '━' | '═' | '┄' | '┅' | '┈' | '┉' | '╌' | '╍' | '⎯'
    )
}

fn is_box_rule_char(ch: char) -> bool {
    is_box_horizontal_char(ch)
        || matches!(
            ch,
            '╭' | '╮'
                | '╰'
                | '╯'
                | '┌'
                | '┐'
                | '└'
                | '┘'
                | '├'
                | '┤'
                | '╞'
                | '╡'
                | '╠'
                | '╣'
                | '╟'
                | '╢'
                | '┠'
                | '┨'
                | '┏'
                | '┓'
                | '┗'
                | '┛'
                | '╔'
                | '╗'
                | '╚'
                | '╝'
                | '┬'
                | '┴'
                | '┼'
        )
}

fn is_box_vertical_left(ch: char) -> bool {
    matches!(ch, '│' | '┃' | '║' | '▎' | '▏' | '▍')
}

fn is_box_vertical_right(ch: char) -> bool {
    matches!(ch, '│' | '┃' | '║' | '▕' | '▐')
}

fn is_horizontal_rule(info: &CursorLineInfo) -> bool {
    let mut horiz = 0usize;
    let mut rule = 0usize;
    let mut non_space = 0usize;
    for &(ch, _, _) in &info.cells {
        if ch.is_whitespace() || ch == '\0' {
            continue;
        }
        non_space += 1;
        if is_box_horizontal_char(ch) {
            horiz += 1;
            rule += 1;
        } else if is_box_rule_char(ch) {
            rule += 1;
        }
    }
    let min_rule = (info.columns * 45 / 100).max(8);
    horiz >= 6 && rule >= min_rule && non_space > 0 && rule * 100 >= non_space * 60
}

fn is_line_blank(info: &CursorLineInfo, inner_left: usize, inner_right: usize) -> bool {
    !info
        .cells
        .iter()
        .any(|&(ch, col, _)| col >= inner_left && col < inner_right && !ch.is_whitespace() && ch != '\0')
}

fn box_side_columns(info: &CursorLineInfo) -> Option<(usize, Option<usize>)> {
    let mut left_border = None;
    for &(ch, col, _) in &info.cells {
        if ch.is_whitespace() || ch == '\0' {
            continue;
        }
        if col <= 3 && is_box_vertical_left(ch) {
            left_border = Some(col);
        }
        break;
    }
    let left = left_border?;
    let mut right_border = None;
    for &(ch, col, _) in info.cells.iter().rev() {
        if ch.is_whitespace() || ch == '\0' {
            continue;
        }
        if col > left + 4 && col + 4 >= info.columns && is_box_vertical_right(ch) {
            right_border = Some(col);
        }
        break;
    }
    Some((left, right_border))
}

fn is_tui_prompt_glyph(ch: char) -> bool {
    matches!(ch, '>' | '❯' | '›' | '»' | 'λ' | '→' | '▸' | '$' | '%' | '#')
}

/// If a TUI input box's top row starts with a prompt glyph like `> `, `❯ `, `› `,
/// returns the column where editable text begins (just after the glyph and its trailing space).
fn detect_tui_prompt_end(
    cells: &[(char, usize, usize)],
    inner_left: usize,
    inner_right: usize,
) -> Option<usize> {
    let mut iter = cells
        .iter()
        .copied()
        .filter(|&(_, col, _)| col >= inner_left && col < inner_right)
        .peekable();
    while let Some(&(ch, col, _)) = iter.peek() {
        if (ch == ' ' || ch == '\0') && col < inner_left + 3 {
            iter.next();
        } else {
            break;
        }
    }
    let (glyph, col, span) = iter.next()?;
    if !is_tui_prompt_glyph(glyph) || col > inner_left + 3 {
        return None;
    }
    let after_glyph = col + span;
    if let Some(&(next_ch, next_col, next_span)) = iter.peek()
        && next_col == after_glyph
        && (next_ch == ' ' || next_ch == '\0')
    {
        return Some((next_col + next_span).min(inner_right));
    }
    Some(after_glyph.min(inner_right))
}

fn line_slice_text(
    cells: &[(char, usize, usize)],
    inner_left: usize,
    inner_right: usize,
) -> (String, Vec<usize>) {
    let mut text = String::new();
    let mut cols = Vec::new();
    for &(ch, col, _) in cells {
        if col < inner_left || col >= inner_right {
            continue;
        }
        text.push(if ch == '\0' { ' ' } else { ch });
        cols.push(col);
    }
    (text, cols)
}

fn is_continuation_prompt(info: &CursorLineInfo) -> bool {
    let (text, _) = line_slice_text(&info.cells, 0, info.columns);
    text.starts_with(">> ") || text.trim_end() == ">>"
}

fn detect_shell_prompt_end(info: &CursorLineInfo) -> Option<usize> {
    let (text, cols) = line_slice_text(&info.cells, 0, info.columns);
    let trimmed = text.trim_end();
    if trimmed.is_empty() || text.starts_with(">> ") || trimmed == ">>" {
        return None;
    }
    // PowerShell: "PS C:\path> ..." or "PS> ..."
    if text.starts_with("PS ") || text.starts_with("PS>") {
        if let Some(gt_idx) = text.find('>') {
            let char_idx = text[..gt_idx].chars().count();
            let mut end_idx = char_idx + 1;
            if text.chars().nth(end_idx) == Some(' ') {
                end_idx += 1;
            }
            return cols
                .get(end_idx)
                .copied()
                .or_else(|| cols.get(char_idx).map(|c| c + 1));
        }
    }
    // Windows cmd.exe: "C:\path>..."
    let mut chs = text.chars();
    if let (Some(drive), Some(':'), Some('\\')) = (chs.next(), chs.next(), chs.next())
        && drive.is_ascii_alphabetic()
        && let Some(gt_idx) = text.find('>')
        && gt_idx < 120
    {
        let char_idx = text[..gt_idx].chars().count();
        let mut end_idx = char_idx + 1;
        if text.chars().nth(end_idx) == Some(' ') {
            end_idx += 1;
        }
        return cols
            .get(end_idx)
            .copied()
            .or_else(|| cols.get(char_idx).map(|c| c + 1));
    }
    // POSIX / Git Bash / WSL: "user@host:path$ " or single-glyph "$ " / "% " / "# " / "❯ " / "λ "
    if let Some(first) = text.chars().next()
        && matches!(first, '$' | '%' | '#' | '❯' | 'λ')
        && matches!(text.chars().nth(1), Some(' ') | None)
    {
        return cols.get(2).copied().or(Some(2.min(info.columns)));
    }
    if let Some(at_idx) = text.find('@')
        && at_idx > 0
        && at_idx < 32
        && let Some(prompt_rel) = text[at_idx..].find("$ ").or_else(|| text[at_idx..].find("# "))
    {
        let end_byte = at_idx + prompt_rel + 2;
        let char_idx = text[..end_byte].chars().count();
        return cols.get(char_idx).copied().or(Some(info.columns));
    }
    None
}

fn row_last_content_end(
    cells: &[(char, usize, usize)],
    left_col: usize,
    inner_right: usize,
) -> usize {
    let mut last_end = left_col;
    for &(ch, col, span) in cells {
        if col < left_col || col >= inner_right {
            continue;
        }
        if !ch.is_whitespace() && ch != '\0' {
            last_end = (col + span).min(inner_right);
        }
    }
    last_end
}

fn visually_fills_to_right_edge(info: &CursorLineInfo) -> bool {
    if info.wrapped_to_next {
        return true;
    }
    let last_end = row_last_content_end(&info.cells, 0, info.columns);
    info.columns >= 8 && last_end >= info.columns.saturating_sub(2)
}

fn build_input_region(
    slice: &[CursorLineInfo],
    inner_left: usize,
    inner_right: usize,
    is_tui_box: bool,
) -> InputRegion {
    let top_info = &slice[0];
    let top_prompt_end = if is_tui_box {
        detect_tui_prompt_end(&top_info.cells, inner_left, inner_right)
    } else {
        detect_shell_prompt_end(top_info)
    };
    let mut rows = Vec::with_capacity(slice.len());
    for (idx, info) in slice.iter().enumerate() {
        let left_col = if idx == 0 {
            top_prompt_end.unwrap_or(inner_left)
        } else if !is_tui_box && is_continuation_prompt(info) {
            (inner_left + 3).min(inner_right)
        } else if is_tui_box && let Some(prompt_end) = top_prompt_end {
            // TUI continuation rows (Codex/Claude/Antigravity) indent with spaces matching the
            // prompt gutter (e.g. "  " under "> " or "› "). Only strip the gutter if all columns
            // in `inner_left..prompt_end` are blank; never strip real user indentation beyond it.
            let gutter_is_blank = !info.cells.iter().any(|&(ch, col, _)| {
                col >= inner_left && col < prompt_end && !ch.is_whitespace() && ch != '\0'
            });
            if gutter_is_blank {
                prompt_end
            } else {
                inner_left
            }
        } else {
            inner_left
        };
        let right_col = row_last_content_end(&info.cells, left_col, inner_right);
        rows.push(InputRowBounds {
            line: info.line,
            left_col,
            right_col,
            inner_right,
            wrapped_to_next: info.wrapped_to_next,
        });
    }
    InputRegion {
        top_line: slice.first().map(|r| r.line).unwrap_or(0),
        bottom_line: slice.last().map(|r| r.line).unwrap_or(0),
        is_tui_box,
        rows,
    }
}

fn trim_tui_top_padding(
    lines: &[CursorLineInfo],
    mut top: usize,
    cursor_idx: usize,
    inner_left: usize,
    inner_right: usize,
) -> usize {
    while top < cursor_idx
        && is_line_blank(&lines[top], inner_left, inner_right)
        && detect_tui_prompt_end(&lines[top + 1].cells, inner_left, inner_right).is_some()
    {
        top += 1;
    }
    top
}

/// Safely identifies the active multi-line input region containing `cursor_line` so that
/// cross-line click-to-move-cursor works across wrapped/multi-line prompts without ever
/// triggering on historical chat output or status bars.
fn detect_input_region(lines: &[CursorLineInfo], cursor_line: i32) -> Option<InputRegion> {
    let cursor_idx = lines.iter().position(|info| info.line == cursor_line)?;
    let cursor_info = &lines[cursor_idx];
    let cols = cursor_info.columns;
    if cols < 4 || is_horizontal_rule(cursor_info) {
        return None;
    }

    // 1. Box-drawn vertical side frame (e.g. `│ > ... │` or `┃ ...`)
    if let Some((left_b, right_b)) = box_side_columns(cursor_info) {
        let mut top = cursor_idx;
        while top > 0
            && !is_horizontal_rule(&lines[top - 1])
            && box_side_columns(&lines[top - 1]) == Some((left_b, right_b))
        {
            top -= 1;
        }
        let mut bot = cursor_idx;
        while bot + 1 < lines.len()
            && !is_horizontal_rule(&lines[bot + 1])
            && box_side_columns(&lines[bot + 1]) == Some((left_b, right_b))
        {
            bot += 1;
        }
        if bot - top + 1 <= 20 && (top > 0 || lines[top].line == 0) {
            let mut inner_left = (left_b + 1).min(cols);
            let inner_right = right_b.unwrap_or(cols).max(inner_left);
            // Skip a single consistent interior padding column after `│` if present.
            if inner_left + 1 < inner_right
                && lines[top..=bot].iter().all(|row| {
                    row.cells
                        .iter()
                        .find(|&&(_, col, _)| col == inner_left)
                        .is_none_or(|&(ch, _, _)| ch == ' ' || ch == '\0')
                })
            {
                inner_left += 1;
            }
            top = trim_tui_top_padding(lines, top, cursor_idx, inner_left, inner_right);
            return Some(build_input_region(
                &lines[top..=bot],
                inner_left,
                inner_right,
                true,
            ));
        }
    }

    // 2. Shaded background input block (e.g. Codex CLI / shaded TUI input bar)
    if let Some(bg) = cursor_info.dominant_bg {
        let mut top = cursor_idx;
        while top > 0
            && lines[top - 1].dominant_bg == Some(bg)
            && !is_horizontal_rule(&lines[top - 1])
        {
            top -= 1;
        }
        let mut bot = cursor_idx;
        while bot + 1 < lines.len()
            && lines[bot + 1].dominant_bg == Some(bg)
            && !is_horizontal_rule(&lines[bot + 1])
        {
            bot += 1;
        }
        // Require a real background boundary above `top` so a uniform fullscreen background
        // is never mistaken for an input box.
        if top > 0 && bot - top + 1 <= 20 {
            top = trim_tui_top_padding(lines, top, cursor_idx, 0, cols);
            return Some(build_input_region(&lines[top..=bot], 0, cols, true));
        }
    }

    // 3. Horizontal-rule sandwiched input box (e.g. Antigravity CLI `agy`, Claude Code, Qwen)
    let top_rule = (0..cursor_idx)
        .rev()
        .take(18)
        .find(|&idx| is_horizontal_rule(&lines[idx]));
    let bot_rule = ((cursor_idx + 1)..lines.len())
        .take(18)
        .find(|&idx| is_horizontal_rule(&lines[idx]));
    if let (Some(tr), Some(br)) = (top_rule, bot_rule)
        && br > tr + 1
        && br - tr - 1 <= 20
    {
        let top = trim_tui_top_padding(lines, tr + 1, cursor_idx, 0, cols);
        let bot = br - 1;
        return Some(build_input_region(&lines[top..=bot], 0, cols, true));
    }

    // 4. Bare shell soft-wrapped / PSReadLine multiline (`>> `) input block
    let mut top = cursor_idx;
    if detect_shell_prompt_end(&lines[top]).is_none() {
        while top > 0 {
            let prev = &lines[top - 1];
            let curr = &lines[top];
            if is_horizontal_rule(prev) || is_line_blank(prev, 0, cols) {
                break;
            }
            if prev.wrapped_to_next
                || is_continuation_prompt(curr)
                || visually_fills_to_right_edge(prev)
            {
                top -= 1;
                if detect_shell_prompt_end(&lines[top]).is_some() {
                    break;
                }
            } else {
                break;
            }
        }
    }
    let mut bot = cursor_idx;
    while bot + 1 < lines.len() {
        let curr = &lines[bot];
        let next = &lines[bot + 1];
        if is_horizontal_rule(next)
            || is_line_blank(next, 0, cols)
            || detect_shell_prompt_end(next).is_some()
        {
            break;
        }
        if curr.wrapped_to_next
            || is_continuation_prompt(next)
            || visually_fills_to_right_edge(curr)
        {
            bot += 1;
        } else {
            break;
        }
    }
    if bot > top {
        let has_wrap = lines[top..bot].iter().any(|r| r.wrapped_to_next);
        let has_prompt = detect_shell_prompt_end(&lines[top]).is_some();
        let has_cont = lines[(top + 1)..=bot].iter().any(is_continuation_prompt);
        if has_wrap || has_prompt || has_cont {
            return Some(build_input_region(&lines[top..=bot], 0, cols, false));
        }
    }

    None
}

fn row_boundary_step(row: &InputRowBounds) -> usize {
    if row.wrapped_to_next {
        return 0;
    }
    // If text reaches the right edge (within 1 cell slack for a wrapping wide CJK char),
    // the next row continues directly with zero hidden separator character.
    if row.right_col > row.left_col && row.right_col >= row.inner_right.saturating_sub(1) {
        return 0;
    }
    // Otherwise the row ended early due to a hard newline (`Shift+Enter`) or a word-wrap space.
    1
}

fn count_forward_steps(
    lines: &[CursorLineInfo],
    region: &InputRegion,
    start: (i32, usize),
    end: (i32, usize),
) -> usize {
    let Some(start_idx) = region.rows.iter().position(|r| r.line == start.0) else {
        return 0;
    };
    let Some(end_idx) = region.rows.iter().position(|r| r.line == end.0) else {
        return 0;
    };
    if start_idx > end_idx {
        return 0;
    }
    let cells_for = |line: i32| -> &[(char, usize, usize)] {
        lines
            .iter()
            .find(|info| info.line == line)
            .map(|info| info.cells.as_slice())
            .unwrap_or(&[])
    };
    if start_idx == end_idx {
        return count_cursor_steps(cells_for(start.0), start.1, end.1).unsigned_abs();
    }

    let mut total = 0usize;
    let first = &region.rows[start_idx];
    let first_right = first.right_col.max(start.1.min(first.inner_right));
    let first_start = start.1.clamp(first.left_col, first_right);
    total += count_cursor_steps(cells_for(first.line), first_start, first_right).unsigned_abs();
    total += row_boundary_step(first);

    for mid in &region.rows[(start_idx + 1)..end_idx] {
        total += count_cursor_steps(cells_for(mid.line), mid.left_col, mid.right_col).unsigned_abs();
        total += row_boundary_step(mid);
    }

    let last = &region.rows[end_idx];
    let last_right = last.right_col.max(end.1.min(last.inner_right));
    let last_end = end.1.clamp(last.left_col, last_right);
    total += count_cursor_steps(cells_for(last.line), last.left_col, last_end).unsigned_abs();
    total
}

fn count_cross_line_steps(
    lines: &[CursorLineInfo],
    region: &InputRegion,
    from: (i32, usize),
    to: (i32, usize),
) -> isize {
    if from == to {
        return 0;
    }
    if from.0 < to.0 || (from.0 == to.0 && from.1 <= to.1) {
        count_forward_steps(lines, region, from, to) as isize
    } else {
        -(count_forward_steps(lines, region, to, from) as isize)
    }
}
