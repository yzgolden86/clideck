//! Ultra-lightweight AI Agent & Subagent runtime monitor (zero daemon, zero extra deps).
//!
//! Combines two layers:
//! 1. Zero-config terminal telemetry: inspects OSC title spinners, BEL notifications,
//!    output bursts, permission prompts, and Claude/Codex subagent lines (`· 2 agents`, etc.).
//! 2. Optional loopback HTTP hook server (`127.0.0.1:<ephemeral>` / `/api/claude-hook`)
//!    compatible with both `CLIDECK_*` and `CLI_MANAGER_NOTIFY_*` hook scripts, receiving
//!    exact `SubagentStart` / `SubagentStop` / `PermissionRequest` / `ToolStart` / `Stop` events.

use cm_terminal::{SessionActivity, SessionState, TabId};
use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AgentStatus {
    #[default]
    Idle,
    Running,
    Attention,
    Done,
    Failed,
}

impl AgentStatus {
    pub fn label(self) -> &'static str {
        crate::i18n::tr(match self {
            Self::Idle => "空闲",
            Self::Running => "运行中",
            Self::Attention => "待确认",
            Self::Done => "已完成",
            Self::Failed => "异常",
        })
    }

    pub fn color_hex(self) -> u32 {
        match self {
            Self::Idle => 0x64748b,
            Self::Running => 0x8b5cf6,
            Self::Attention => 0xff9e64,
            Self::Done => 0x3dd68c,
            Self::Failed => 0xf25e5e,
        }
    }
}

pub(crate) fn format_elapsed_duration(duration: Duration) -> String {
    let secs = duration.as_secs();
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m{:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h{:02}m", secs / 3600, (secs % 3600) / 60)
    }
}

#[cfg(windows)]
#[repr(C)]
struct FlashWindowInfo {
    cb_size: u32,
    hwnd: isize,
    dw_flags: u32,
    u_count: u32,
    dw_timeout: u32,
}

#[cfg(windows)]
struct MainWindowSearch {
    process_id: u32,
    hwnd: isize,
}

#[cfg(windows)]
const GW_OWNER: u32 = 4;
#[cfg(windows)]
const FLASHW_TRAY: u32 = 0x00000002;
#[cfg(windows)]
const FLASHW_TIMERNOFG: u32 = 0x0000000c;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
}

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn EnumWindows(
        callback: Option<unsafe extern "system" fn(isize, isize) -> i32>,
        lparam: isize,
    ) -> i32;
    fn GetWindowThreadProcessId(hwnd: isize, process_id: *mut u32) -> u32;
    fn IsWindowVisible(hwnd: isize) -> i32;
    fn GetWindow(hwnd: isize, command: u32) -> isize;
    fn GetForegroundWindow() -> isize;
    fn FlashWindowEx(info: *mut FlashWindowInfo) -> i32;
}

#[cfg(windows)]
unsafe extern "system" fn find_main_window(hwnd: isize, lparam: isize) -> i32 {
    let search = unsafe { &mut *(lparam as *mut MainWindowSearch) };
    let mut process_id = 0;
    if unsafe { IsWindowVisible(hwnd) != 0 }
        && unsafe { GetWindowThreadProcessId(hwnd, &mut process_id) != 0 }
        && process_id == search.process_id
        && unsafe { GetWindow(hwnd, GW_OWNER) == 0 }
    {
        search.hwnd = hwnd;
        0
    } else {
        1
    }
}

#[cfg(windows)]
fn current_process_main_window() -> isize {
    let mut search = MainWindowSearch {
        process_id: unsafe { GetCurrentProcessId() },
        hwnd: 0,
    };
    unsafe {
        EnumWindows(
            Some(find_main_window),
            &mut search as *mut MainWindowSearch as isize,
        );
    }
    search.hwnd
}

#[cfg(windows)]
pub(crate) fn is_app_window_foreground() -> bool {
    let foreground = unsafe { GetForegroundWindow() };
    if foreground == 0 { return false; }
    let mut process_id = 0;
    unsafe { GetWindowThreadProcessId(foreground, &mut process_id) != 0 && process_id == GetCurrentProcessId() }
}

#[cfg(not(windows))]
pub(crate) fn is_app_window_foreground() -> bool {
    true
}

#[cfg(windows)]
pub(crate) fn flash_taskbar_if_background() {
    let hwnd = current_process_main_window();
    let foreground = unsafe { GetForegroundWindow() };
    if hwnd == 0 || foreground == hwnd {
        return;
    }
    let mut info = FlashWindowInfo {
        cb_size: std::mem::size_of::<FlashWindowInfo>() as u32,
        hwnd,
        dw_flags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        u_count: 3,
        dw_timeout: 0,
    };
    unsafe {
        FlashWindowEx(&mut info);
    }
}

#[cfg(not(windows))]
pub(crate) fn flash_taskbar_if_background() {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SubagentEntry {
    pub id: String,
    pub label: String,
    pub detail: String,
    pub active: bool,
    pub from_hook: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimelineKind {
    Prompt,
    Tool,
    Subagent,
    Attention,
    Done,
    Error,
}

impl TimelineKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Prompt => "提问",
            Self::Tool => "工具",
            Self::Subagent => "子代理",
            Self::Attention => "待确认",
            Self::Done => "完成",
            Self::Error => "异常",
        }
    }

    pub fn color_hex(self) -> u32 {
        match self {
            Self::Prompt => 0x60a5fa,
            Self::Tool => 0x38bdf8,
            Self::Subagent => 0xa78bfa,
            Self::Attention => 0xff9e64,
            Self::Done => 0x3dd68c,
            Self::Error => 0xf25e5e,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TimelineEvent {
    pub seq: u64,
    pub time_label: String,
    pub kind: TimelineKind,
    pub title: String,
    pub detail: String,
    pub line: Option<i64>,
}

const MAX_TIMELINE_EVENTS: usize = 200;

fn current_hms() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Approximate local time via UTC+8 offset if TZ unavailable? Use chrono-free or simple HH:MM:SS?
    // Actually cm-core already uses chrono, or we can format local time cleanly using std/Win32 or chrono!
    // Let's format local HH:MM:SS via Win32 GetLocalTime on Windows, UTC fallback otherwise.
    #[cfg(windows)]
    {
        #[repr(C)]
        struct SystemTime {
            w_year: u16,
            w_month: u16,
            w_day_of_week: u16,
            w_day: u16,
            w_hour: u16,
            w_minute: u16,
            w_second: u16,
            w_milliseconds: u16,
        }
        unsafe extern "system" {
            fn GetLocalTime(lp_system_time: *mut SystemTime);
        }
        let mut st = SystemTime {
            w_year: 0,
            w_month: 0,
            w_day_of_week: 0,
            w_day: 0,
            w_hour: 0,
            w_minute: 0,
            w_second: 0,
            w_milliseconds: 0,
        };
        unsafe { GetLocalTime(&mut st) };
        let _ = secs;
        format!("{:02}:{:02}:{:02}", st.w_hour, st.w_minute, st.w_second)
    }
    #[cfg(not(windows))]
    {
        let day_secs = secs % 86_400;
        format!(
            "{:02}:{:02}:{:02}",
            day_secs / 3600,
            (day_secs % 3600) / 60,
            day_secs % 60
        )
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct TabAgentTelemetry {
    pub status: AgentStatus,
    pub status_detail: Option<String>,
    pub subagents: Vec<SubagentEntry>,
    pub timeline: Vec<TimelineEvent>,
    timeline_seq: u64,
    pub screen_subagent_count: usize,
    pub seen_running: bool,
    pub hook_controlled: bool,
    pub herdr_controlled: bool,
    pub last_output_bytes: u64,
    pub last_output_seen_at: Option<Instant>,
    last_user_typing_at: Option<Instant>,
    last_resize_at: Option<Instant>,
    has_submitted_prompt: bool,
    autonomous_output_streak: u8,
    pub run_started_at: Option<Instant>,
    pub last_run_duration: Option<Duration>,
}

impl TabAgentTelemetry {
    /// Record interactive user input so typing echo / paste echo never falsely triggers `Running`,
    /// while Enter submission (`is_submit = true`) lifts any startup/typing grace immediately.
    pub fn note_user_input(&mut self, is_submit: bool, now: Instant) {
        self.clear_handled_attention(now);
        if is_submit {
            self.has_submitted_prompt = true;
            self.last_user_typing_at = None;
        } else {
            self.last_user_typing_at = Some(now);
            self.autonomous_output_streak = 0;
        }
    }

    /// Record terminal resize so `SIGWINCH` / ConPTY redraw bytes never falsely trigger `Running`.
    pub fn note_resize(&mut self, now: Instant) {
        self.last_resize_at = Some(now);
        self.autonomous_output_streak = 0;
    }
    pub fn transition_to(&mut self, status: AgentStatus, now: Instant) {
        match (self.status, status) {
            (current, AgentStatus::Running) if current != AgentStatus::Running => {
                if self.run_started_at.is_none() {
                    self.run_started_at = Some(now);
                    self.last_run_duration = None;
                }
            }
            (AgentStatus::Running, next) if next != AgentStatus::Running => {
                if let Some(started) = self.run_started_at.take() {
                    self.last_run_duration = Some(now.saturating_duration_since(started));
                }
            }
            _ => {}
        }
        self.status = status;
    }

    pub fn duration_label(&self, now: Instant) -> Option<String> {
        let duration = if self.status == AgentStatus::Running {
            self.run_started_at
                .map(|started| now.saturating_duration_since(started))
        } else if matches!(
            self.status,
            AgentStatus::Done | AgentStatus::Attention | AgentStatus::Failed
        ) {
            self.last_run_duration
        } else {
            None
        }?;
        (duration.as_secs() >= 1).then(|| format_elapsed_duration(duration))
    }

    pub fn push_timeline(
        &mut self,
        kind: TimelineKind,
        title: impl Into<String>,
        detail: impl Into<String>,
        line: Option<i64>,
    ) {
        let title = title.into();
        let detail = detail.into();
        if title.trim().is_empty() && detail.trim().is_empty() {
            return;
        }
        // Deduplicate back-to-back identical events.
        if self
            .timeline
            .last()
            .is_some_and(|last| last.kind == kind && last.title == title && last.detail == detail)
        {
            return;
        }
        self.timeline_seq = self.timeline_seq.wrapping_add(1);
        if self.timeline.len() >= MAX_TIMELINE_EVENTS {
            self.timeline.remove(0);
        }
        self.timeline.push(TimelineEvent {
            seq: self.timeline_seq,
            time_label: current_hms(),
            kind,
            title,
            detail,
            line,
        });
    }

    pub fn record_user_prompt(&mut self, raw_line: &str, line: Option<i64>) {
        let cleaned = raw_line
            .trim()
            .trim_start_matches(|c: char| matches!(c, '❯' | '›' | '>' | '»' | '│' | '$' | '#' | ' '))
            .trim();
        // Strip PowerShell prompt prefix like `PS E:\Dev\foo> `
        let cleaned = if let Some(rest) = cleaned.strip_prefix("PS ") {
            rest.split_once('>').map(|(_, r)| r.trim()).unwrap_or(cleaned)
        } else {
            cleaned
        };
        if cleaned.is_empty()
            || cleaned.starts_with("Ask Codex")
            || cleaned.starts_with("Try \"")
        {
            return;
        }
        let summary: String = cleaned.chars().take(120).collect();
        self.push_timeline(TimelineKind::Prompt, "发送指令", summary, line);
    }
    pub fn active_subagents(&self) -> usize {
        let hook_active = self.subagents.iter().filter(|s| s.active).count();
        if self.hook_controlled {
            hook_active
        } else {
            hook_active.max(self.screen_subagent_count)
        }
    }

    pub fn mark_focused(&mut self) {
        if matches!(self.status, AgentStatus::Done | AgentStatus::Attention) {
            self.transition_to(AgentStatus::Idle, Instant::now());
            self.status_detail = None;
        }
    }

    fn clear_handled_attention(&mut self, now: Instant) {
        if self.status == AgentStatus::Attention {
            self.transition_to(AgentStatus::Idle, now);
            self.status_detail = None;
        }
    }

    pub fn apply_hook(&mut self, event: &HookPayload, tab_focused: bool, abs_line: Option<i64>) {
        let now = Instant::now();
        if !self.hook_controlled {
            self.subagents.retain(|s| s.from_hook);
            self.hook_controlled = true;
        }
        match event.event.as_str() {
            "SessionStart" => {
                self.transition_to(AgentStatus::Idle, now);
                self.status_detail = event.source.clone();
            }
            "UserPromptSubmit" | "PreInvocation" => {
                self.transition_to(AgentStatus::Running, now);
                self.seen_running = true;
                self.status_detail = Some("思考中".into());
                if event.event == "UserPromptSubmit" {
                    let msg = event
                        .message
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("提交新一轮对话");
                    self.push_timeline(TimelineKind::Prompt, "用户提问", msg, abs_line);
                }
            }
            "ToolStart" | "AgentToolStart" => {
                self.transition_to(AgentStatus::Running, now);
                self.seen_running = true;
                let tool = event
                    .tool_name
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("工具");
                self.status_detail = Some(format!("执行 {tool}"));
                self.push_timeline(
                    TimelineKind::Tool,
                    format!("调用 {tool}"),
                    event.message.as_deref().unwrap_or(""),
                    abs_line,
                );
            }
            "ToolStop" | "AgentToolStop" => {
                if self.status == AgentStatus::Running {
                    self.status_detail = Some("处理结果".into());
                }
            }
            "SubagentStart" => {
                self.transition_to(AgentStatus::Running, now);
                self.seen_running = true;
                let id = event
                    .agent_id
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("sub-{}", self.subagents.len() + 1));
                let label = event
                    .agent_type
                    .clone()
                    .filter(|s| !s.is_empty())
                    .or_else(|| event.title.clone().filter(|s| !s.is_empty()))
                    .unwrap_or_else(|| "Subagent".into());
                let detail = event
                    .message
                    .clone()
                    .filter(|s| !s.is_empty())
                    .or_else(|| event.tool_name.clone().filter(|s| !s.is_empty()))
                    .unwrap_or_else(|| "运行中".into());
                if let Some(existing) = self.subagents.iter_mut().find(|s| s.id == id) {
                    existing.label = label;
                    existing.detail = detail;
                    existing.active = true;
                    existing.from_hook = true;
                } else {
                    evict_subagent_if_full(&mut self.subagents);
                    self.subagents.push(SubagentEntry {
                        id,
                        label: label.clone(),
                        detail: detail.clone(),
                        active: true,
                        from_hook: true,
                    });
                }
                self.push_timeline(
                    TimelineKind::Subagent,
                    format!("子代理 · {}", event.agent_type.as_deref().unwrap_or("Subagent")),
                    event.message.as_deref().unwrap_or("开始运行"),
                    abs_line,
                );
                self.status_detail = Some(format!("{} 个子代理运行中", self.active_subagents()));
            }
            "SubagentStop" => {
                if let Some(id) = event.agent_id.as_deref().filter(|s| !s.is_empty()) {
                    if let Some(entry) = self.subagents.iter_mut().find(|s| s.id == id) {
                        entry.active = false;
                        entry.detail = "已完成".into();
                    }
                } else if let Some(entry) = self.subagents.iter_mut().rev().find(|s| s.active) {
                    entry.active = false;
                    entry.detail = "已完成".into();
                }
                let remaining = self.active_subagents();
                if remaining > 0 {
                    self.status_detail = Some(format!("{remaining} 个子代理运行中"));
                } else if self.status == AgentStatus::Running {
                    self.status_detail = Some("汇总结果".into());
                }
            }
            "PermissionRequest" => {
                self.transition_to(AgentStatus::Attention, now);
                let detail = event
                    .message
                    .clone()
                    .filter(|s| !s.is_empty())
                    .or_else(|| event.tool_name.clone().map(|t| format!("等待授权: {t}")))
                    .unwrap_or_else(|| "等待确认".into());
                self.push_timeline(TimelineKind::Attention, "等待人工确认", &detail, abs_line);
                self.status_detail = Some(detail);
            }
            "Notification" => {
                let message = event.message.as_deref().unwrap_or_default();
                let title = event.title.as_deref().unwrap_or_default();
                let detail = if !message.trim().is_empty() { message } else { title };
                if is_approval_or_question(detail) {
                    self.transition_to(AgentStatus::Attention, now);
                    self.status_detail = Some(detail.to_owned());
                    self.push_timeline(TimelineKind::Attention, "等待人工确认", detail, abs_line);
                }
            }
            "PermissionResult" => {
                self.transition_to(AgentStatus::Running, now);
                self.seen_running = true;
                self.status_detail = Some("已继续执行".into());
            }
            "Stop" => {
                for entry in &mut self.subagents {
                    if entry.active {
                        entry.active = false;
                        entry.detail = "已结束".into();
                    }
                }
                self.transition_to(if tab_focused {
                    AgentStatus::Idle
                } else {
                    AgentStatus::Done
                }, now);
                self.push_timeline(
                    TimelineKind::Done,
                    "回合完成",
                    event.message.as_deref().unwrap_or("智能体已结束当前任务"),
                    abs_line,
                );
                self.status_detail = if tab_focused {
                    None
                } else {
                    Some("本轮已完成".into())
                };
            }
            "StopFailure" | "Interrupt" => {
                for entry in &mut self.subagents {
                    entry.active = false;
                }
                self.transition_to(if event.event == "StopFailure" {
                    AgentStatus::Failed
                } else {
                    AgentStatus::Idle
                }, now);
                if event.event == "StopFailure" {
                    self.push_timeline(
                        TimelineKind::Error,
                        "执行异常",
                        event.message.as_deref().unwrap_or("任务中断或报错"),
                        abs_line,
                    );
                }
                self.status_detail = event.message.clone().or_else(|| {
                    (event.event == "StopFailure").then(|| "执行异常".into())
                });
            }
            _ => {}
        }
    }

    pub fn update_from_terminal(
        &mut self,
        state: SessionState,
        osc_title: Option<&str>,
        activity: SessionActivity,
        visible_lines: &[String],
        tab_focused: bool,
        now: Instant,
    ) {
        if let SessionState::Exited(code) = state {
            for entry in &mut self.subagents {
                entry.active = false;
            }
            self.screen_subagent_count = 0;
            self.transition_to(match code {
                Some(0) | None => AgentStatus::Idle,
                Some(_) => AgentStatus::Failed,
            }, now);
            self.status_detail = code.filter(|c| *c != 0).map(|c| format!("退出码 {c}"));
            return;
        }

        // Always detect subagent counters from live screen lines (even if hooks aren't installed).
        let (detected_count, detected_names) = detect_screen_subagents(visible_lines);
        self.screen_subagent_count = detected_count;
        if !self.hook_controlled {
            self.subagents.retain(|s| s.from_hook);
            for (idx, name) in detected_names.into_iter().enumerate() {
                evict_subagent_if_full(&mut self.subagents);
                self.subagents.push(SubagentEntry {
                    id: format!("screen-{idx}"),
                    label: name,
                    detail: "运行中".into(),
                    active: true,
                    from_hook: false,
                });
            }
        }

        if self.hook_controlled || self.herdr_controlled {
            return;
        }

        let new_bytes = activity.output_bytes > self.last_output_bytes;
        if new_bytes {
            self.last_output_bytes = activity.output_bytes;
            self.last_output_seen_at = Some(now);
            let is_typing_echo = self
                .last_user_typing_at
                .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(500));
            let is_resize_redraw = self
                .last_resize_at
                .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(800));
            if !is_typing_echo && !is_resize_redraw {
                self.autonomous_output_streak = self.autonomous_output_streak.saturating_add(1);
            } else {
                self.autonomous_output_streak = 0;
            }
        } else if self
            .last_output_seen_at
            .is_some_and(|t| now.saturating_duration_since(t) >= Duration::from_millis(1200))
        {
            self.autonomous_output_streak = 0;
        }

        let title_spinning = osc_title.is_some_and(has_spinner_or_active_title);
        let tail_start = visible_lines.len().saturating_sub(14);
        let tail = &visible_lines[tail_start..];
        let screen_attention = screen_has_attention_prompt(tail);
        let screen_working = tail.iter().any(|line| looks_like_working_line(line));
        let persistent_tui = looks_like_persistent_tui_ui(tail);
        let bare_shell_prompt = !persistent_tui
            && tail
                .iter()
                .rev()
                .take(4)
                .any(|line| looks_like_bare_shell_prompt(line));
        let recent_output = self
            .last_output_seen_at
            .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(1600));
        let quiet_threshold = if persistent_tui {
            // Persistent AI TUIs (Codex / Antigravity / Claude Code) keep their input box
            // permanently visible while running; allow longer silent pauses during tool/API calls.
            Duration::from_secs(6)
        } else {
            Duration::from_secs(4)
        };
        let quiet_long_enough = self
            .last_output_seen_at
            .is_some_and(|t| now.saturating_duration_since(t) >= quiet_threshold);
        let sustained_autonomous_output =
            self.has_submitted_prompt && self.autonomous_output_streak >= 3;

        if screen_attention {
            self.transition_to(AgentStatus::Attention, now);
            self.status_detail = Some("等待确认".into());
        } else if title_spinning
            || screen_working
            || sustained_autonomous_output
            || (detected_count > 0 && recent_output)
        {
            self.transition_to(AgentStatus::Running, now);
            self.seen_running = true;
            self.status_detail = if detected_count > 0 {
                Some(format!("{detected_count} 个子代理"))
            } else {
                Some("运行中".into())
            };
        } else if self.seen_running && !tab_focused && quiet_long_enough && (bare_shell_prompt || persistent_tui) {
            self.transition_to(AgentStatus::Done, now);
            self.seen_running = false;
            self.has_submitted_prompt = false;
            self.status_detail = Some("本轮已完成".into());
        } else if !recent_output
            && (bare_shell_prompt || quiet_long_enough)
            && self.status == AgentStatus::Running
        {
            if !tab_focused && self.seen_running {
                self.transition_to(AgentStatus::Done, now);
                self.seen_running = false;
                self.has_submitted_prompt = false;
                self.status_detail = Some("本轮已完成".into());
            } else {
                self.transition_to(AgentStatus::Idle, now);
                self.has_submitted_prompt = false;
                self.status_detail = None;
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct HookPayload {
    pub tab_id: String,
    pub event: String,
    pub source: Option<String>,
    pub title: Option<String>,
    pub message: Option<String>,
    pub agent_id: Option<String>,
    pub agent_type: Option<String>,
    pub tool_name: Option<String>,
    pub session_id: Option<String>,
}

impl HookPayload {
    fn from_json_slice(bytes: &[u8]) -> Option<Self> {
        let val: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        let obj = val.as_object()?;
        let str_field = |k: &str| {
            obj.get(k)
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        };
        let session_id = str_field("sessionId")
            .or_else(|| str_field("session_id"))
            .or_else(|| str_field("conversationId"))
            .or_else(|| str_field("conversation_id"))
            .or_else(|| str_field("threadId"))
            .or_else(|| str_field("thread_id"))
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        Some(Self {
            tab_id: str_field("tabId")?,
            event: str_field("event")?,
            source: str_field("source"),
            title: str_field("title"),
            message: str_field("message"),
            agent_id: str_field("agentId"),
            agent_type: str_field("agentType"),
            tool_name: str_field("toolName"),
            session_id,
        })
    }
}

pub(crate) struct AgentHookServer {
    pub port: u16,
    pub token: String,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl AgentHookServer {
    pub fn start() -> Result<(Self, async_channel::Receiver<HookPayload>), String> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let token = generate_hook_token()?;
        let (sender, receiver) = async_channel::bounded(128);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = stop.clone();
        let expected_token = token.clone();
        let active_connections = Arc::new(AtomicUsize::new(0));
        let active_for_thread = active_connections.clone();
        let thread = std::thread::Builder::new()
            .name("clideck-hook-server".into())
            .spawn(move || {
                while !stop_flag.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            if active_for_thread.fetch_add(1, Ordering::AcqRel) >= 8 {
                                active_for_thread.fetch_sub(1, Ordering::AcqRel);
                                let mut stream = stream;
                                let _ = stream.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n");
                                continue;
                            }
                            let token = expected_token.clone();
                            let sender = sender.clone();
                            let active = active_for_thread.clone();
                            let _ = std::thread::Builder::new().name("clideck-hook-client".into()).spawn(move || {
                                let _ = handle_hook_connection(stream, &token, &sender);
                                active.fetch_sub(1, Ordering::AcqRel);
                            });
                        }
                        Err(_) if stop_flag.load(Ordering::Acquire) => break,
                        Err(_) => break,
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok((
            Self {
                port,
                token,
                stop,
                thread: Some(thread),
            },
            receiver,
        ))
    }

    pub fn inject_env(&self, tab_id: TabId, env: &mut HashMap<String, String>) {
        let port = self.port.to_string();
        let tab = format!("clideck-tab-{}", tab_id.0);
        let url = format!("http://127.0.0.1:{port}/api/claude-hook");
        env.entry("CLIDECK_HOOK_URL".into()).or_insert(url);
        env.entry("CLIDECK_HOOK_PORT".into()).or_insert_with(|| port.clone());
        env.entry("CLIDECK_HOOK_TOKEN".into())
            .or_insert_with(|| self.token.clone());
        env.entry("CLIDECK_TAB_ID".into())
            .or_insert_with(|| tab.clone());
        // Compatible with existing Claude Code / Codex hooks configured for CLI-Manager.
        env.entry("CLI_MANAGER_NOTIFY_PORT".into()).or_insert(port);
        env.entry("CLI_MANAGER_NOTIFY_TOKEN".into())
            .or_insert_with(|| self.token.clone());
        env.entry("CLI_MANAGER_TAB_ID".into()).or_insert(tab);
    }
}

impl Drop for AgentHookServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

pub(crate) fn parse_hook_tab_id(raw: &str) -> Option<TabId> {
    raw.trim()
        .strip_prefix("clideck-tab-")
        .and_then(|id| id.parse::<u64>().ok())
        .map(TabId)
}

fn handle_hook_connection(
    mut stream: TcpStream,
    expected_token: &str,
    sender: &async_channel::Sender<HookPayload>,
) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    let deadline = Instant::now() + Duration::from_millis(1500);
    stream.set_read_timeout(Some(Duration::from_millis(250)))?;
    stream.set_write_timeout(Some(Duration::from_millis(250)))?;

    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    let mut header_end = None;
    let mut content_length = 0usize;
    loop {
        if Instant::now() >= deadline {
            let _ = stream.write_all(b"HTTP/1.1 408 Request Timeout\r\nContent-Length: 0\r\n\r\n");
            return Ok(());
        }
        let n = match stream.read(&mut chunk) {
            Ok(n) => n,
            Err(error) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => continue,
            Err(error) => return Err(error),
        };
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if header_end.is_none() {
            if let Some(pos) = find_subsequence(&buf, b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let headers = String::from_utf8_lossy(&buf[..pos]);
                for line in headers.lines().skip(1) {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            content_length = match v.trim().parse::<usize>() {
                                Ok(length) if length <= 64 * 1024 => length,
                                _ => {
                                    let _ = stream.write_all(b"HTTP/1.1 413 Payload Too Large\r\nContent-Length: 0\r\n\r\n");
                                    return Ok(());
                                }
                            };
                        }
                    }
                }
            }
        }
        if buf.len() > 70 * 1024 {
            let _ = stream.write_all(b"HTTP/1.1 413 Payload Too Large\r\nContent-Length: 0\r\n\r\n");
            return Ok(());
        }
        if let Some(end) = header_end {
            if buf.len() >= end + content_length {
                break;
            }
        }
    }

    let Some(end) = header_end else {
        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        return Ok(());
    };
    let head = String::from_utf8_lossy(&buf[..end]);
    let first_line = head.lines().next().unwrap_or("");
    if !first_line.starts_with("POST /api/claude-hook HTTP/") {
        let _ = stream.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n");
        return Ok(());
    }
    let authorized = head.lines().skip(1).any(|line| {
        line.split_once(':').is_some_and(|(k, v)| {
            k.trim().eq_ignore_ascii_case("authorization")
                && v.trim().strip_prefix("Bearer ").is_some_and(|token| constant_time_eq(token.as_bytes(), expected_token.as_bytes()))
        })
    });
    if !authorized {
        let _ = stream.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n");
        return Ok(());
    }
    let body_end = (end + content_length).min(buf.len());
    let body = &buf[end..body_end];
    if let Some(payload) = HookPayload::from_json_slice(body) {
        if sender.try_send(payload).is_ok() {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
        } else {
            let _ = stream.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n");
        }
    } else {
        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
    }
    Ok(())
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let mut difference = left.len() ^ right.len();
    for index in 0..left.len().max(right.len()) {
        difference |= usize::from(left.get(index).copied().unwrap_or(0) ^ right.get(index).copied().unwrap_or(0));
    }
    difference == 0
}

fn generate_hook_token() -> Result<String, String> {
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        unsafe extern "system" { fn BCryptGenRandom(algorithm: isize, buffer: *mut u8, length: u32, flags: u32) -> i32; }
        let mut bytes = [0u8; 32];
        let status = unsafe { BCryptGenRandom(0, bytes.as_mut_ptr(), bytes.len() as u32, 2) };
        if status < 0 { return Err(format!("BCryptGenRandom failed: 0x{:08x}", status as u32)); }
        return Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect());
    }
    #[cfg(not(windows))]
    {
        use std::io::Read;
        let mut bytes = [0u8; 32];
        std::fs::File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut bytes)).map_err(|error| error.to_string())?;
        Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
    }
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod security_tests {
    use super::*;

    #[test]
    fn bearer_comparison_requires_exact_constant_time_value() {
        assert!(constant_time_eq(b"same-token", b"same-token"));
        assert!(!constant_time_eq(b"same-token", b"same-tokeN"));
        assert!(!constant_time_eq(b"short", b"longer"));
    }

    #[test]
    fn hook_token_has_256_bits_of_random_material() {
        let first = generate_hook_token().unwrap();
        let second = generate_hook_token().unwrap();
        assert_eq!(first.len(), 64);
        assert_ne!(first, second);
    }
}

fn has_spinner_or_active_title(title: &str) -> bool {
    title
        .chars()
        .any(|c| ('\u{2800}'..='\u{28ff}').contains(&c) || matches!(c, '✳' | '✻' | '✽' | '✢' | '✶'))
}

fn looks_like_working_line(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || looks_like_bare_shell_prompt(trimmed) {
        return false;
    }
    if trimmed
        .chars()
        .next()
        .is_some_and(|c| ('\u{2801}'..='\u{28ff}').contains(&c))
    {
        return true;
    }
    if let Some(first) = trimmed.chars().next()
        && matches!(
            first,
            '✳' | '✻' | '✽' | '✢' | '✶' | '◐' | '◓' | '◑' | '◒' | '◰' | '◱' | '◲' | '◳' | '◴'
                | '◵' | '◶' | '◷'
        )
    {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    // Codex active status sub-line (`└ Tip: ...`) is rendered exclusively beneath its live
    // Working/Reasoning spinner widget and disappears as soon as the turn finishes.
    if trimmed.starts_with("└ ") && lower.contains("tip:") {
        return true;
    }
    lower.contains("esc to interrupt")
        || lower.contains("ctrl+c to interrupt")
        || lower.contains("esc to cancel")
        || lower.contains("ctrl+c to cancel")
        || lower.contains("working (")
        || lower.contains("thinking...")
        || lower.contains("thinking…")
        || lower.contains("working...")
        || lower.contains("working…")
        || lower.contains("running tool")
        || lower.contains("running command")
        || lower.contains("running subagent")
        || lower.contains("running bash")
        || lower.contains("searching...")
        || lower.contains("searching…")
        || lower.contains("waiting for background")
        || lower.contains("compacting conversation")
        || lower.contains("reconnecting...")
}

fn looks_like_attention_prompt(line: &str) -> bool {
    if looks_like_bare_shell_prompt(line) {
        return false;
    }
    let lower = line.to_ascii_lowercase();
    lower.contains("do you want to proceed")
        || lower.contains("allow once")
        || lower.contains("allow for this session")
        || lower.contains("yes, allow")
        || lower.contains("approve this")
        || lower.contains("[y/n]")
        || lower.contains("(y/n)")
        || lower.contains("waiting for approval")
}

fn screen_has_attention_prompt(lines: &[String]) -> bool {
    let nonempty = lines
        .iter()
        .rev()
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>();
    if nonempty
        .first()
        .is_some_and(|line| looks_like_bare_shell_prompt(line))
    {
        return false;
    }
    nonempty
        .into_iter()
        .take(5)
        .any(|line| looks_like_attention_prompt(line))
}

fn is_approval_or_question(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    [
        "permission",
        "approval",
        "approve",
        "allow once",
        "allow for this session",
        "do you want",
        "would you like",
        "proceed?",
        "confirm?",
        "yes/no",
        "y/n",
        "[y/n]",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
        || value.trim().ends_with('?')
}

fn evict_subagent_if_full(subagents: &mut Vec<SubagentEntry>) {
    if subagents.len() < 24 {
        return;
    }
    let index = subagents
        .iter()
        .position(|entry| !entry.active)
        .unwrap_or(0);
    subagents.remove(index);
}

/// Interactive AI TUI frames (Codex, Antigravity CLI, Claude Code, etc.) keep their input bar
/// permanently rendered at the bottom of the screen even while actively running a turn.
fn looks_like_persistent_tui_ui(tail: &[String]) -> bool {
    tail.iter().rev().take(6).any(|line| {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        trimmed.starts_with('❯')
            || trimmed.starts_with("› ")
            || trimmed.starts_with("> ")
            || trimmed.contains("Ask Codex")
            || trimmed.contains("Try \"")
            || lower.contains("? for shortcuts")
            || lower.contains("← for agents")
            || lower.contains("tab to queue message")
            || lower.contains("shift+tab to cycle")
    })
}

/// Bare shell prompts (`PS C:\...>`, `C:\...>`, `user@host:~$`) disappear while a foreground
/// command executes and reappear only after it finishes.
fn looks_like_bare_shell_prompt(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    if (trimmed.starts_with("PS ") || trimmed.starts_with("PS>")) && trimmed.ends_with('>') {
        return true;
    }
    let mut chars = trimmed.chars();
    if let (Some(drive), Some(':'), Some('\\')) = (chars.next(), chars.next(), chars.next())
        && drive.is_ascii_alphabetic()
        && trimmed.ends_with('>')
    {
        return true;
    }
    if let Some(at) = trimmed.find('@')
        && at > 0
        && at < 32
        && (trimmed.ends_with('$') || trimmed.ends_with('#'))
    {
        return true;
    }
    false
}

/// Parse live subagent counts from Claude Code / Codex status bars and task rows,
/// e.g. `← 1 agent`, `· 2 local agents`, `Running 3 subagents`, `Task(Explore)`.
pub(crate) fn detect_screen_subagents(lines: &[String]) -> (usize, Vec<String>) {
    let mut max_count = 0usize;
    let mut names: Vec<String> = Vec::new();
    let tail_start = lines.len().saturating_sub(22);
    for line in &lines[tail_start..] {
        let lower = line.to_ascii_lowercase();
        if lower.contains("agent") || lower.contains("subagent") || lower.contains("background task")
        {
            let tokens: Vec<&str> = lower
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|t| !t.is_empty())
                .collect();
            for window in tokens.windows(2) {
                if let Ok(n) = window[0].parse::<usize>() {
                    if n > 0
                        && n <= 64
                        && matches!(
                            window[1],
                            "agent" | "agents" | "subagent" | "subagents" | "local" | "background"
                        )
                    {
                        max_count = max_count.max(n);
                    }
                }
            }
            for window in tokens.windows(3) {
                if let Ok(n) = window[0].parse::<usize>() {
                    if n > 0
                        && n <= 64
                        && matches!(window[1], "local" | "running" | "active" | "background")
                        && matches!(window[2], "agent" | "agents" | "subagent" | "subagents" | "task" | "tasks")
                    {
                        max_count = max_count.max(n);
                    }
                }
            }
        }
        // Detect named subagent invocations like `Task(Explore)` or `Agent(Researcher)`
        for prefix in ["Task(", "Agent(", "Subagent("] {
            if let Some(rest) = line.split(prefix).nth(1) {
                if let Some(name) = rest.split([')', ',', ':']).next() {
                    let clean = name.trim().trim_matches('"').trim_matches('\'');
                    if !clean.is_empty() && clean.len() <= 32 && !names.iter().any(|n| n == clean) {
                        names.push(clean.to_string());
                    }
                }
            }
        }
    }
    if max_count > names.len() {
        for idx in names.len()..max_count {
            names.push(format!("子代理 #{}", idx + 1));
        }
    }
    (max_count.max(names.len()), names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_claude_and_codex_subagent_lines_without_false_positives() {
        let static_codex_hint = vec!["← for agents · ? for shortcuts".to_string()];
        assert_eq!(detect_screen_subagents(&static_codex_hint), (0, vec![]));

        let claude_running = vec![
            "▸ bypass permissions on (shift+tab to cycle) · ← 1 agent".to_string(),
        ];
        let (count, names) = detect_screen_subagents(&claude_running);
        assert_eq!(count, 1);
        assert_eq!(names.len(), 1);

        let multi = vec![
            "Task(Codebase Explorer) searching crates".to_string(),
            "Running 2 local agents in background".to_string(),
        ];
        let (count, names) = detect_screen_subagents(&multi);
        assert_eq!(count, 2);
        assert_eq!(names[0], "Codebase Explorer");
    }

    #[test]
    fn hook_lifecycle_tracks_subagents_attention_and_done_transitions() {
        let mut t = TabAgentTelemetry::default();
        t.apply_hook(
            &HookPayload {
                tab_id: "clideck-tab-2".into(),
                event: "SubagentStart".into(),
                source: Some("claude".into()),
                title: None,
                message: Some("Inspecting conpty.rs".into()),
                agent_id: Some("ag-1".into()),
                agent_type: Some("Explore".into()),
                tool_name: None,
                session_id: None,
            },
            false,
            Some(12),
        );
        assert_eq!(t.status, AgentStatus::Running);
        assert_eq!(t.active_subagents(), 1);
        assert_eq!(t.subagents[0].label, "Explore");
        assert_eq!(t.timeline.last().and_then(|e| e.line), Some(12));

        t.apply_hook(
            &HookPayload {
                tab_id: "clideck-tab-2".into(),
                event: "PermissionRequest".into(),
                source: Some("claude".into()),
                title: None,
                message: None,
                agent_id: None,
                agent_type: None,
                tool_name: Some("Bash".into()),
                session_id: None,
            },
            false,
            Some(18),
        );
        assert_eq!(t.status, AgentStatus::Attention);

        t.apply_hook(
            &HookPayload {
                tab_id: "clideck-tab-2".into(),
                event: "Stop".into(),
                source: Some("claude".into()),
                title: None,
                message: None,
                agent_id: None,
                agent_type: None,
                tool_name: None,
                session_id: None,
            },
            false,
            Some(25),
        );
        assert_eq!(t.status, AgentStatus::Done);
        assert_eq!(t.active_subagents(), 0);
        t.mark_focused();
        assert_eq!(t.status, AgentStatus::Idle);
    }

    #[test]
    fn focus_and_input_clear_handled_attention() {
        let now = Instant::now();
        let mut telemetry = TabAgentTelemetry::default();
        telemetry.transition_to(AgentStatus::Attention, now);
        telemetry.status_detail = Some("approval".into());
        telemetry.mark_focused();
        assert_eq!(telemetry.status, AgentStatus::Idle);
        assert!(telemetry.status_detail.is_none());
        telemetry.transition_to(AgentStatus::Attention, now);
        telemetry.note_user_input(false, now);
        assert_eq!(telemetry.status, AgentStatus::Idle);
    }

    #[test]
    fn ordinary_notification_does_not_block_and_subagents_are_capped() {
        let mut telemetry = TabAgentTelemetry::default();
        telemetry.apply_hook(
            &HookPayload {
                tab_id: "tab-1".into(),
                event: "Notification".into(),
                source: None,
                title: Some("Task completed".into()),
                message: Some("A normal status update".into()),
                agent_id: None,
                agent_type: None,
                tool_name: None,
                session_id: None,
            },
            false,
            None,
        );
        assert_eq!(telemetry.status, AgentStatus::Idle);
        telemetry.apply_hook(
            &HookPayload {
                tab_id: "tab-1".into(),
                event: "Notification".into(),
                source: None,
                title: Some("Permission required".into()),
                message: Some("Allow once?".into()),
                agent_id: None,
                agent_type: None,
                tool_name: None,
                session_id: None,
            },
            false,
            None,
        );
        assert_eq!(telemetry.status, AgentStatus::Attention);
        for index in 0..40 {
            telemetry.apply_hook(
                &HookPayload {
                    tab_id: "tab-1".into(),
                    event: "SubagentStart".into(),
                    source: None,
                    title: None,
                    message: None,
                    agent_id: Some(format!("agent-{index}")),
                    agent_type: Some("worker".into()),
                    tool_name: None,
                    session_id: None,
                },
                false,
                None,
            );
        }
        assert_eq!(telemetry.subagents.len(), 24);
        assert_eq!(telemetry.subagents.first().unwrap().id, "agent-16");
    }

    #[test]
    fn screen_attention_uses_only_bottom_nonempty_lines_and_ignores_shell_prompt() {
        let shell = vec!["allow once".to_string(), r"PS C:work>".to_string()];
        assert!(!screen_has_attention_prompt(&shell));
        let recent = vec![
            "allow once".to_string(),
            String::new(),
            String::new(),
            "ordinary output".to_string(),
            "more output".to_string(),
            "another output".to_string(),
            "still working".to_string(),
            "bottom".to_string(),
        ];
        assert!(!screen_has_attention_prompt(&recent));
    }

    #[test]
    fn elapsed_duration_formats_and_tracks_running_to_done() {
        assert_eq!(format_elapsed_duration(Duration::from_secs(18)), "18s");
        assert_eq!(format_elapsed_duration(Duration::from_secs(188)), "3m08s");
        assert_eq!(format_elapsed_duration(Duration::from_secs(4330)), "1h12m");

        let started = Instant::now();
        let mut telemetry = TabAgentTelemetry::default();
        telemetry.transition_to(AgentStatus::Running, started);
        assert_eq!(telemetry.duration_label(started + Duration::from_secs(68)).as_deref(), Some("1m08s"));
        telemetry.transition_to(AgentStatus::Done, started + Duration::from_secs(252));
        assert_eq!(telemetry.duration_label(started + Duration::from_secs(300)).as_deref(), Some("4m12s"));
        assert!(telemetry.run_started_at.is_none());
    }

    #[test]
    fn herdr_controlled_status_ignores_terminal_quiet_timeout_but_honors_exit() {
        let now = Instant::now();
        let mut telemetry = TabAgentTelemetry {
            herdr_controlled: true,
            seen_running: true,
            last_output_seen_at: Some(now - Duration::from_secs(8)),
            ..TabAgentTelemetry::default()
        };
        telemetry.transition_to(AgentStatus::Running, now - Duration::from_secs(10));

        telemetry.update_from_terminal(
            SessionState::Running,
            None,
            SessionActivity {
                output_bytes: 1,
                ..SessionActivity::default()
            },
            &[],
            false,
            now,
        );
        assert_eq!(telemetry.status, AgentStatus::Running);

        telemetry.update_from_terminal(
            SessionState::Exited(Some(7)),
            None,
            SessionActivity::default(),
            &[],
            false,
            now + Duration::from_millis(20),
        );
        assert_eq!(telemetry.status, AgentStatus::Failed);
        assert_eq!(telemetry.status_detail.as_deref(), Some("退出码 7"));
    }

    #[test]
    fn terminal_status_keeps_running_through_short_tool_call_pauses() {
        let now = Instant::now();
        let mut telemetry = TabAgentTelemetry {
            seen_running: true,
            last_output_bytes: 10,
            last_output_seen_at: Some(now - Duration::from_secs(3)),
            ..TabAgentTelemetry::default()
        };
        telemetry.transition_to(AgentStatus::Running, now - Duration::from_secs(10));
        let activity = SessionActivity {
            output_bytes: 10,
            ..SessionActivity::default()
        };

        telemetry.update_from_terminal(
            SessionState::Running,
            None,
            activity,
            &[],
            false,
            now,
        );
        assert_eq!(telemetry.status, AgentStatus::Running);

        telemetry.update_from_terminal(
            SessionState::Running,
            None,
            activity,
            &[],
            false,
            now + Duration::from_secs(1),
        );
        assert_eq!(telemetry.status, AgentStatus::Done);
    }

    #[test]
    fn bell_and_unsubmitted_background_output_do_not_trigger_false_attention_or_done() {
        let base = Instant::now();
        let mut telemetry = TabAgentTelemetry::default();
        let idle_lines = vec!["PS E:\\Dev\\repo> ".to_string()];

        // 1. Stray BEL (\x07) in a background terminal must NOT trigger Attention.
        telemetry.update_from_terminal(
            SessionState::Running,
            None,
            SessionActivity {
                output_bytes: 16,
                bell_count: 1,
                ..SessionActivity::default()
            },
            &idle_lines,
            false,
            base,
        );
        assert_eq!(telemetry.status, AgentStatus::Idle);

        // 2. Repeated background output bursts without a submitted prompt must NOT fake Running -> Done.
        for step in 1..=5_u64 {
            telemetry.update_from_terminal(
                SessionState::Running,
                None,
                SessionActivity {
                    output_bytes: 16 + step * 32,
                    bell_count: 1,
                    ..SessionActivity::default()
                },
                &idle_lines,
                false,
                base + Duration::from_secs(3) + Duration::from_millis(step * 250),
            );
            assert_eq!(telemetry.status, AgentStatus::Idle);
        }

        // 3. Submitting a real prompt enters Running -> Done, then resets so later idle redraws stay quiet.
        let submit_at = base + Duration::from_secs(10);
        telemetry.note_user_input(true, submit_at);
        for step in 1..=3_u64 {
            telemetry.update_from_terminal(
                SessionState::Running,
                None,
                SessionActivity {
                    output_bytes: 200 + step * 64,
                    bell_count: 1,
                    ..SessionActivity::default()
                },
                &["streaming answer...".to_string()],
                false,
                submit_at + Duration::from_millis(step * 250),
            );
        }
        assert_eq!(telemetry.status, AgentStatus::Running);

        let done_at = submit_at + Duration::from_secs(8);
        telemetry.update_from_terminal(
            SessionState::Running,
            None,
            SessionActivity {
                output_bytes: 392,
                bell_count: 1,
                ..SessionActivity::default()
            },
            &idle_lines,
            false,
            done_at,
        );
        assert_eq!(telemetry.status, AgentStatus::Done);
        telemetry.mark_focused();
        assert_eq!(telemetry.status, AgentStatus::Idle);

        for step in 1..=4_u64 {
            telemetry.update_from_terminal(
                SessionState::Running,
                None,
                SessionActivity {
                    output_bytes: 400 + step * 32,
                    bell_count: 1,
                    ..SessionActivity::default()
                },
                &idle_lines,
                false,
                done_at + Duration::from_secs(2) + Duration::from_millis(step * 250),
            );
            assert_eq!(telemetry.status, AgentStatus::Idle);
        }
    }

    #[test]
    fn hook_server_validates_bearer_token_and_delivers_payload() {
        let (server, rx) = AgentHookServer::start().unwrap();
        let body = r#"{"tabId":"clideck-tab-7","event":"SubagentStart","agentId":"a1","agentType":"Researcher"}"#;
        let mut bad = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        let bad_req = format!(
            "POST /api/claude-hook HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer wrong\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        bad.write_all(bad_req.as_bytes()).unwrap();
        let mut resp = [0u8; 64];
        let n = bad.read(&mut resp).unwrap();
        assert!(String::from_utf8_lossy(&resp[..n]).contains("401"));

        let mut ok = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        let ok_req = format!(
            "POST /api/claude-hook HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{}",
            server.token,
            body.len(),
            body
        );
        ok.write_all(ok_req.as_bytes()).unwrap();
        let n = ok.read(&mut resp).unwrap();
        assert!(String::from_utf8_lossy(&resp[..n]).contains("200"));

        let received = rx.recv_blocking().unwrap();
        assert_eq!(parse_hook_tab_id(&received.tab_id), Some(TabId(7)));
        assert_eq!(received.agent_type.as_deref(), Some("Researcher"));
    }

    #[test]
    fn timeline_records_prompts_strips_prefixes_and_enforces_cap() {
        let mut t = TabAgentTelemetry::default();
        t.record_user_prompt("PS E:\\Dev> cargo test --workspace", Some(-42));
        assert_eq!(t.timeline.len(), 1);
        assert_eq!(t.timeline[0].kind, TimelineKind::Prompt);
        assert_eq!(t.timeline[0].title, "发送指令");
        assert_eq!(t.timeline[0].detail, "cargo test --workspace");
        assert_eq!(t.timeline[0].line, Some(-42));

        // Empty or prompt-only lines are ignored
        t.record_user_prompt("   >   ", Some(-41));
        assert_eq!(t.timeline.len(), 1);

        // Cap at MAX_TIMELINE_EVENTS
        for i in 0..(MAX_TIMELINE_EVENTS + 15) {
            t.push_timeline(TimelineKind::Tool, format!("tool-{i}"), "", Some(i as i64));
        }
        assert_eq!(t.timeline.len(), MAX_TIMELINE_EVENTS);
        assert_eq!(t.timeline.last().unwrap().title, format!("tool-{}", MAX_TIMELINE_EVENTS + 14));
    }

    #[test]
    fn codex_active_reasoning_with_persistent_input_stays_running_until_genuinely_finished() {
        let start = Instant::now();
        let mut t = TabAgentTelemetry::default();
        t.note_user_input(true, start);

        // Exact Codex v0.180+ screen while streaming reasoning with permanent input box visible
        let active_codex_lines = vec![
            "• 论文一的中英文正文和补充材料已经同步。".to_string(),
            "I'm considering the reliability of the actual clock system; ... finaliz...".to_string(),
            "  └ Tip: The leader key is ctrl+x. Press it to begin common key chords.".to_string(),
            "› Ask Codex to do anything".to_string(),
            "GPT-6.3 Astra · routing group max · E:\\Dev".to_string(),
            "← for agents · ? for shortcuts".to_string(),
        ];

        // Enters Running immediately (detected via `└ Tip:` active widget)
        t.update_from_terminal(
            SessionState::Running,
            None,
            SessionActivity { output_bytes: 500, ..SessionActivity::default() },
            &active_codex_lines,
            true,
            start + Duration::from_millis(500),
        );
        assert_eq!(t.status, AgentStatus::Running);

        // Even after a 3-second quiet pause while `› Ask Codex` is permanently visible,
        // it MUST stay Running (previously dropped to Idle/green after 1.6s!).
        let silent_tool_pause_lines = vec![
            "• Ran python edit.py".to_string(),
            "› Ask Codex to do anything".to_string(),
            "← for agents · ? for shortcuts".to_string(),
        ];
        t.update_from_terminal(
            SessionState::Running,
            None,
            SessionActivity { output_bytes: 500, ..SessionActivity::default() },
            &silent_tool_pause_lines,
            true,
            start + Duration::from_millis(3500),
        );
        assert_eq!(t.status, AgentStatus::Running);

        // Sustained autonomous output (e.g., Codex shimmer / streaming tokens without `└ Tip:`)
        // keeps and re-enters Running, while user typing does NOT trigger Running.
        for step in 1..=3 {
            t.update_from_terminal(
                SessionState::Running,
                None,
                SessionActivity { output_bytes: 500 + step * 80, ..SessionActivity::default() },
                &silent_tool_pause_lines,
                true,
                start + Duration::from_millis(3500 + step * 250),
            );
        }
        assert_eq!(t.status, AgentStatus::Running);

        // Once truly finished (0 new bytes for >= 6s, no working widget), settles cleanly to Idle/Done
        t.update_from_terminal(
            SessionState::Running,
            None,
            SessionActivity { output_bytes: 740, ..SessionActivity::default() },
            &silent_tool_pause_lines,
            false,
            start + Duration::from_millis(11000),
        );
        assert_eq!(t.status, AgentStatus::Done);
    }

    #[test]
    fn typing_and_resizing_in_idle_codex_never_falsely_trigger_running() {
        let start = Instant::now();
        let mut t = TabAgentTelemetry::default();
        let idle_codex = vec![
            "› Ask Codex to do anything".to_string(),
            "← for agents · ? for shortcuts".to_string(),
        ];
        // Initialize past startup grace
        t.update_from_terminal(
            SessionState::Running,
            None,
            SessionActivity { output_bytes: 100, ..SessionActivity::default() },
            &idle_codex,
            true,
            start,
        );
        // Simulate continuous user typing echoes every 200ms
        for step in 1..=6 {
            let now = start + Duration::from_millis(3000 + step * 200);
            t.note_user_input(false, now - Duration::from_millis(30));
            t.update_from_terminal(
                SessionState::Running,
                None,
                SessionActivity { output_bytes: 100 + step * 12, ..SessionActivity::default() },
                &idle_codex,
                true,
                now,
            );
        }
        assert_eq!(t.status, AgentStatus::Idle);

        // Simulate window resize redraw bursts
        for step in 1..=4 {
            let now = start + Duration::from_millis(5000 + step * 200);
            t.note_resize(now - Duration::from_millis(50));
            t.update_from_terminal(
                SessionState::Running,
                None,
                SessionActivity { output_bytes: 200 + step * 120, ..SessionActivity::default() },
                &idle_codex,
                true,
                now,
            );
        }
        assert_eq!(t.status, AgentStatus::Idle);
    }
}
