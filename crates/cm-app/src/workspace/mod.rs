//! Native terminal workspace: recursive split layout, drag-to-split tabs,
//! custom GPU wallpaper layer, AI agent/subagent monitor, and independent tab entities.
pub(crate) mod agent_monitor;
pub(crate) mod clipboard_media;
pub(crate) mod herdr_bridge;
mod grid;
mod terminal_view;

use crate::ui::{
    AppView,
    components::{ButtonStyle, button, icon_button, text_input::TextInput},
    icons::{Icon, cli_brand_logo, clideck_logo, icon},
    theme::{Theme, resolve_terminal_colors},
};
use agent_monitor::{
    AgentHookServer, AgentStatus, SubagentEntry, TimelineEvent, TimelineKind, flash_taskbar_if_background,
    parse_hook_tab_id,
};
use herdr_bridge::{HerdrServerInfo, HerdrTerminalInfo, HerdrUpdateState};
use cm_core::git_head::read_git_branch;
use cm_pty::{
    external::{ExternalTab, launch_external_console, launch_windows_terminal},
    shell::{PtySpawnSpec, ShellHistoryMode, apply_shell_history_isolation, build_shell_launch},
};
use cm_terminal::{DropEdge, LayoutManager, PaneId, PaneNode, SplitAxis, SplitId, TabId};
use gpui::{
    AnyElement, App, Bounds, Context, CursorStyle, Entity, EventEmitter, FontWeight, Hsla,
    KeyBinding, MouseButton, ObjectFit, Pixels, Point, Subscription, Window, actions, anchored,
    canvas, deferred, div, img, point, prelude::*, px, relative, rgb,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use terminal_view::{TerminalEvent, TerminalView};

#[derive(Clone, Debug)]
pub(crate) struct OpenEmbeddedTerminal {
    pub project_id: String,
    pub title: String,
    pub cli_tool: String,
    pub spec: PtySpawnSpec,
    pub herdr_address: Option<String>,
}
impl EventEmitter<OpenEmbeddedTerminal> for AppView {}

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = workspace, no_json)]
pub(crate) struct SelectTab {
    pub index: usize,
}

actions!(
    workspace,
    [
        NewTerminal,
        CloseTerminal,
        NextTerminal,
        PreviousTerminal,
        SplitRight,
        SplitDown,
        ToggleSidebar,
        FindInTerminal,
        ZoomIn,
        ZoomOut,
        ZoomReset
    ]
);
pub(crate) fn bind_keys(cx: &mut App) {
    terminal_view::bind_keys(cx);
    let mut bindings = vec![
        KeyBinding::new("ctrl-shift-t", NewTerminal, None),
        KeyBinding::new("ctrl-shift-w", CloseTerminal, None),
        KeyBinding::new("ctrl-tab", NextTerminal, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTerminal, None),
        KeyBinding::new("alt-right", NextTerminal, None),
        KeyBinding::new("alt-left", PreviousTerminal, None),
        KeyBinding::new("ctrl-\\", SplitRight, None),
        KeyBinding::new("ctrl-shift-d", SplitRight, None),
        KeyBinding::new("ctrl-shift-e", SplitDown, None),
        KeyBinding::new("ctrl-shift-f", FindInTerminal, None),
        KeyBinding::new("ctrl-b", ToggleSidebar, None),
        KeyBinding::new("ctrl-=", ZoomIn, None),
        KeyBinding::new("ctrl--", ZoomOut, None),
        KeyBinding::new("ctrl-0", ZoomReset, None),
    ];
    for idx in 1..=9 {
        bindings.push(KeyBinding::new(
            &format!("ctrl-{idx}"),
            SelectTab { index: idx - 1 },
            None,
        ));
    }
    cx.bind_keys(bindings);
}

struct TerminalTab {
    view: Entity<TerminalView>,
    _subscription: Subscription,
}

#[derive(Clone, Copy)]
struct SplitDrag {
    split: SplitId,
    axis: SplitAxis,
    bounds: Bounds<Pixels>,
}

#[derive(Clone)]
struct TabDrag {
    tab: TabId,
    source_pane: PaneId,
    title: String,
    cli_tool: String,
    theme: Theme,
}

impl gpui::Render for TabDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(28.))
            .px(px(12.))
            .rounded_full()
            .bg(self.theme.surface)
            .border_1()
            .border_color(self.theme.accent)
            .shadow_lg()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(self.theme.text)
            .child(cli_brand_logo(&self.cli_tool, 15., self.theme))
            .child(self.title.clone())
    }
}

struct TabTooltip {
    title: String,
    cwd: Option<String>,
    status: Option<AgentStatus>,
    herdr_address: Option<String>,
    theme: Theme,
}

impl gpui::Render for TabTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let teal: Hsla = rgb(0x14b8a6).into();
        div()
            .max_w(px(520.))
            .p(px(9.))
            .rounded(px(6.))
            .bg(t.surface)
            .border_1()
            .border_color(t.border_strong)
            .shadow_md()
            .text_color(t.text)
            .text_size(px(11.))
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.title.clone()),
            )
            .when_some(self.cwd.clone(), |s, cwd| {
                s.child(
                    div()
                        .text_size(px(10.))
                        .text_color(t.text_secondary)
                        .child(cwd),
                )
            })
            .when_some(self.herdr_address.clone(), |s, addr| {
                s.child(
                    div()
                        .text_size(px(10.))
                        .text_color(teal)
                        .child(format!("Herdr 编排：{addr}（关闭标签仅断开视图，后台保活）")),
                )
            })
            .when_some(self.status, |s, status| {
                let color: Hsla = rgb(status.color_hex()).into();
                s.child(
                    div()
                        .text_size(px(10.))
                        .text_color(color)
                        .child(format!("状态：{}", status.label())),
                )
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TabDropZone {
    Left,
    Right,
    Top,
    Bottom,
    Center,
}

impl TabDropZone {
    fn label(self) -> &'static str {
        match self {
            Self::Left => "向左分屏",
            Self::Right => "向右分屏",
            Self::Top => "向上分屏",
            Self::Bottom => "向下分屏",
            Self::Center => "合并到此窗格",
        }
    }

    fn edge(self) -> Option<DropEdge> {
        match self {
            Self::Left => Some(DropEdge::Left),
            Self::Right => Some(DropEdge::Right),
            Self::Top => Some(DropEdge::Top),
            Self::Bottom => Some(DropEdge::Bottom),
            Self::Center => None,
        }
    }
}

#[derive(Clone, Copy)]
struct TabMenu {
    tab: TabId,
    pane: PaneId,
    position: Point<Pixels>,
}

#[derive(Clone, Copy)]
struct PaneMenu {
    pane: PaneId,
    position: Point<Pixels>,
}

#[derive(Clone)]
pub(crate) struct HerdrMenu {
    pub term: HerdrTerminalInfo,
    pub position: Point<Pixels>,
}

pub(crate) struct WorkspaceHost {
    pub layout: LayoutManager,
    tabs: HashMap<TabId, TerminalTab>,
    next_id: u64,
    maximized: Option<PaneId>,
    dragging: Option<SplitDrag>,
    split_bounds: Arc<Mutex<HashMap<SplitId, Bounds<Pixels>>>>,
    pane_bounds: Arc<Mutex<HashMap<PaneId, Bounds<Pixels>>>>,
    tab_drop: Option<(PaneId, TabDropZone)>,
    tab_menu: Option<TabMenu>,
    pane_menu: Option<PaneMenu>,
    pub herdr_menu: Option<HerdrMenu>,
    subagent_drawer_tab: Option<TabId>,
    timeline_open: bool,
    timeline_filter: Option<TimelineKind>,
    pub find_open: bool,
    find_pending: bool,
    pub find_input: Option<Entity<TextInput>>,
    _find_sub: Option<Subscription>,
    hook_server: Option<AgentHookServer>,
    cwd_git_cache: HashMap<PathBuf, Option<String>>,
    viewport_size: (f32, f32),
    pub external_ids: HashSet<String>,
    pub herdr_bin: Option<PathBuf>,
    pub herdr_server: HerdrServerInfo,
    pub herdr_terminals: Vec<HerdrTerminalInfo>,
    pub herdr_section_collapsed: bool,
    pub herdr_update_state: HerdrUpdateState,
    zoom: f32,
    focus_pending: bool,
}

impl Default for WorkspaceHost {
    fn default() -> Self {
        Self {
            layout: LayoutManager::new(PaneId(1)),
            tabs: HashMap::new(),
            next_id: 2,
            maximized: None,
            dragging: None,
            split_bounds: Arc::default(),
            pane_bounds: Arc::default(),
            tab_drop: None,
            tab_menu: None,
            pane_menu: None,
            herdr_menu: None,
            subagent_drawer_tab: None,
            timeline_open: false,
            timeline_filter: None,
            find_open: false,
            find_pending: false,
            find_input: None,
            _find_sub: None,
            hook_server: None,
            cwd_git_cache: HashMap::new(),
            viewport_size: (1200., 760.),
            external_ids: HashSet::new(),
            herdr_bin: None,
            herdr_server: HerdrServerInfo::default(),
            herdr_terminals: Vec::new(),
            herdr_section_collapsed: false,
            herdr_update_state: HerdrUpdateState::Idle,
            zoom: 0.,
            focus_pending: false,
        }
    }
}

impl WorkspaceHost {
    fn id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
    fn active(&self) -> Option<TabId> {
        self.layout.root().active_tab(self.layout.focused_pane())
    }
    pub fn hook_port(&self) -> Option<u16> {
        self.hook_server.as_ref().map(|s| s.port)
    }
}

fn resolve_drop_zone(
    point: Point<Pixels>,
    bounds: Bounds<Pixels>,
    same_pane: bool,
) -> TabDropZone {
    let w = f32::from(bounds.size.width).max(1.);
    let h = f32::from(bounds.size.height).max(1.);
    let rx = ((f32::from(point.x - bounds.left())) / w).clamp(0., 1.);
    let ry = ((f32::from(point.y - bounds.top())) / h).clamp(0., 1.);
    if !same_pane && (0.28..=0.72).contains(&rx) && (0.25..=0.75).contains(&ry) {
        return TabDropZone::Center;
    }
    let dx = rx - 0.5;
    let dy = ry - 0.5;
    if dx.abs() >= dy.abs() {
        if dx < 0. {
            TabDropZone::Left
        } else {
            TabDropZone::Right
        }
    } else if dy < 0. {
        TabDropZone::Top
    } else {
        TabDropZone::Bottom
    }
}

impl AppView {
    pub fn start_agent_hook_server(&mut self, cx: &mut Context<Self>) {
        if self.workspace.hook_server.is_some() || !self.state.settings.enable_agent_hooks {
            return;
        }
        let Ok((server, rx)) = AgentHookServer::start() else {
            return;
        };
        self.workspace.hook_server = Some(server);
        cx.spawn(async move |this, cx| {
            while let Ok(payload) = rx.recv().await {
                if this
                    .update(cx, |this, cx| {
                        let target_tab = parse_hook_tab_id(&payload.tab_id)
                            .filter(|id| this.workspace.tabs.contains_key(id))
                            .or_else(|| this.workspace.active());
                        if let Some(tab_id) = target_tab {
                            if let Some(entry) = this.workspace.tabs.get(&tab_id) {
                                entry.view.update(cx, |view, cx| {
                                    view.apply_hook(&payload, cx);
                                });
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn sync_hook_server_state(&mut self, cx: &mut Context<Self>) {
        if self.state.settings.enable_agent_hooks {
            self.start_agent_hook_server(cx);
        } else {
            self.workspace.hook_server = None;
        }
    }

    pub fn update_terminal_themes(&mut self, theme: Theme, cx: &mut Context<Self>) {
        let settings = self.active_settings().clone();
        let term_colors = resolve_terminal_colors(&settings, theme);
        let transparent_bg = self.resolve_wallpaper_path(&settings).is_some();
        for tab in self.workspace.tabs.values() {
            tab.view.update(cx, |view, cx| {
                view.theme = theme;
                view.term_colors = term_colors;
                view.font_family = settings.terminal_font_family.clone();
                view.font_size = (settings.terminal_font_size + self.workspace.zoom).clamp(8., 40.);
                view.line_height = settings.terminal_line_height;
                view.cursor_style = settings.terminal_cursor_style.clone();
                view.transparent_bg = transparent_bg;
                view.copy_on_select = settings.copy_on_select;
                view.right_click_action = settings.right_click_action.clone();
                view.sync_theme_colors();
                cx.notify();
            });
        }
    }

    pub fn shutdown_terminals(&mut self, cx: &mut Context<Self>) {
        self.workspace.hook_server = None;
        for entry in self.workspace.tabs.values() {
            entry.view.update(cx, |view, _| view.shutdown());
        }
        self.workspace.tabs.clear();
    }

    pub fn resolve_wallpaper_path(&self, settings: &cm_core::settings::AppSettings) -> Option<PathBuf> {
        if !settings.bg_enabled {
            return None;
        }
        let raw = settings.bg_image_path.trim();
        if raw.is_empty() {
            return None;
        }
        let path = PathBuf::from(raw);
        let resolved = if path.is_absolute() {
            path
        } else {
            self.state.paths.backgrounds_dir().join(path)
        };
        resolved.is_file().then_some(resolved)
    }

    fn estimate_initial_grid(&self, target_pane: PaneId) -> (u16, u16) {
        let settings = self.active_settings();
        let font_size = (settings.terminal_font_size + self.workspace.zoom).clamp(8., 40.);
        let cell_w = (font_size * 0.62).max(6.);
        let cell_h = (font_size * settings.terminal_line_height.clamp(1.0, 2.2) + 2.).max(14.);
        let (pane_w, pane_h) = self
            .workspace
            .pane_bounds
            .lock()
            .ok()
            .and_then(|map| map.get(&target_pane).copied())
            .map(|b| (f32::from(b.size.width), f32::from(b.size.height)))
            .unwrap_or_else(|| {
                let (vw, vh) = self.workspace.viewport_size;
                let sidebar = if self.sidebar_hidden {
                    0.
                } else {
                    settings.sidebar_width + 4.
                };
                ((vw - sidebar - 24.).max(320.), (vh - 110.).max(220.))
            });
        let cols = (((pane_w - 24.).max(240.) / cell_w).floor() as u16).clamp(40, 320);
        let rows = (((pane_h - 18.).max(140.) / cell_h).floor() as u16).clamp(12, 120);
        (cols, rows)
    }

    pub fn open_embedded(&mut self, request: OpenEmbeddedTerminal, cx: &mut Context<Self>) {
        let tab = TabId(self.workspace.id());
        self.open_embedded_with_id(tab, request, cx);
    }

    pub fn open_embedded_with_id(
        &mut self,
        tab: TabId,
        mut request: OpenEmbeddedTerminal,
        cx: &mut Context<Self>,
    ) {
        if request.herdr_address.is_none() {
            if let Some(server) = &self.workspace.hook_server {
                server.inject_env(tab, &mut request.spec.env);
            }
        }
        let t = self.t();
        let settings = self.active_settings().clone();
        let term_colors = resolve_terminal_colors(&settings, t);
        let family = settings.terminal_font_family.clone();
        let font_size = (settings.terminal_font_size + self.workspace.zoom).clamp(8., 40.);
        let line_height = settings.terminal_line_height;
        let cursor_style = settings.terminal_cursor_style.clone();
        let transparent_bg = self.resolve_wallpaper_path(&settings).is_some();
        let copy_on_select = settings.copy_on_select;
        let right_click_action = settings.right_click_action.clone();
        let clipboard_dir = self.state.paths.clipboard_dir();
        let target_pane = self.workspace.layout.focused_pane();
        let (init_cols, init_rows) = self.estimate_initial_grid(target_pane);
        let view = cx.new(|cx| {
            TerminalView::new(
                request.clone(),
                t,
                term_colors,
                family,
                font_size,
                line_height,
                cursor_style,
                transparent_bg,
                copy_on_select,
                right_click_action,
                clipboard_dir,
                init_cols,
                init_rows,
                cx,
            )
        });
        let subscription = cx.subscribe(&view, move |this, _, event, cx| match event {
            TerminalEvent::Changed => {
                this.sync_running(cx);
                cx.notify();
            }
            TerminalEvent::NeedsAttention => {
                if this.state.settings.taskbar_flash_on_notify && !this.is_smoke_test {
                    flash_taskbar_if_background();
                }
                this.sync_running(cx);
                cx.notify();
            }
            TerminalEvent::Focused => {
                let _ = this.workspace.layout.activate_tab(tab);
                this.sync_active_tab_flags(cx);
                if let Some(entry) = this.workspace.tabs.get(&tab) {
                    let id = &entry.view.read(cx).request.project_id;
                    if !id.is_empty() {
                        this.state.selected = Some(id.clone());
                    }
                }
                cx.notify();
            }
            TerminalEvent::Copied => {
                this.message(Ok("已复制到剪贴板".into()), cx);
            }
            TerminalEvent::LinkOpened(msg) => {
                this.message(Ok(msg.clone()), cx);
            }
            TerminalEvent::Notice(result) => {
                this.message(result.clone(), cx);
            }
            TerminalEvent::Command(command) => match *command {
                "close" => this.close_terminal(tab, cx),
                "herdr-kill" => this.kill_herdr_tab(tab, cx),
                "restart" => this.restart_terminal(tab, cx),
                "external" => this.external_terminal(tab, cx),
                "split-right" => this.split_terminal(SplitAxis::Horizontal, cx),
                "split-down" => this.split_terminal(SplitAxis::Vertical, cx),
                "timeline" => {
                    this.workspace.timeline_open = !this.workspace.timeline_open;
                    cx.notify();
                }
                "find" => {
                    this.workspace.find_pending = true;
                    cx.notify();
                }
                "explorer" => {
                    if let Some(cwd) = this
                        .workspace
                        .tabs
                        .get(&tab)
                        .and_then(|e| e.view.read(cx).request.spec.cwd.clone())
                    {
                        this.open_explorer(cwd, cx);
                    }
                }
                _ => {}
            },
        });
        let _ = self.workspace.layout.open_tab(tab);
        self.workspace.tabs.insert(
            tab,
            TerminalTab {
                view: view.clone(),
                _subscription: subscription,
            },
        );
        self.sync_active_tab_flags(cx);
        self.sync_running(cx);
        cx.emit(request);
        cx.notify();
        self.workspace.focus_pending = true;
    }

    fn sync_active_tab_flags(&mut self, cx: &mut Context<Self>) {
        let focused_tab = self.workspace.active();
        for (&tab_id, entry) in &self.workspace.tabs {
            let active = Some(tab_id) == focused_tab;
            entry.view.update(cx, |view, _| {
                view.is_active_tab = active;
                if active {
                    view.agent.mark_focused();
                }
            });
        }
    }

    pub fn sync_running(&mut self, cx: &Context<Self>) {
        self.state.open_ids = self.workspace.external_ids.clone();
        for entry in self.workspace.tabs.values() {
            let terminal = entry.view.read(cx);
            if terminal.running() && !terminal.request.project_id.is_empty() {
                self.state
                    .open_ids
                    .insert(terminal.request.project_id.clone());
            }
        }
    }

    /// Aggregate live AI agent status & active subagent count for a project row in the sidebar.
    pub fn project_agent_summary(
        &self,
        project_id: &str,
        cx: &Context<Self>,
    ) -> (Option<AgentStatus>, usize) {
        let mut best: Option<AgentStatus> = None;
        let mut subagents = 0usize;
        let rank = |s: AgentStatus| match s {
            AgentStatus::Attention => 4,
            AgentStatus::Running => 3,
            AgentStatus::Failed => 2,
            AgentStatus::Done => 1,
            AgentStatus::Idle => 0,
        };
        for entry in self.workspace.tabs.values() {
            let view = entry.view.read(cx);
            if view.request.project_id == project_id && view.running() {
                subagents += view.agent.active_subagents();
                let st = view.agent.status;
                if best.is_none_or(|cur| rank(st) > rank(cur)) {
                    best = Some(st);
                }
            }
        }
        (best, subagents)
    }

    /// Count how many live embedded terminal tabs are currently running.
    pub fn running_terminal_count(&self, cx: &Context<Self>) -> usize {
        self.workspace
            .tabs
            .values()
            .filter(|entry| entry.view.read(cx).running())
            .count()
    }

    /// Count how many live tabs currently have an actively running AI agent or subagent.
    pub fn active_running_agent_count(&self, cx: &Context<Self>) -> usize {
        self.workspace
            .tabs
            .values()
            .filter(|entry| {
                let view = entry.view.read(cx);
                view.running()
                    && (view.agent.status == AgentStatus::Running
                        || view.agent.active_subagents() > 0)
            })
            .count()
    }

    pub(crate) fn shell_history_mode(&self, project_id: Option<&str>) -> ShellHistoryMode {
        match self.state.settings.terminal_history_mode.as_str() {
            "global" => ShellHistoryMode::Global,
            "project" => {
                if let Some(id) = project_id.filter(|s| !s.trim().is_empty()) {
                    let safe: String = id
                        .chars()
                        .map(|c| {
                            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                                c
                            } else {
                                '_'
                            }
                        })
                        .collect();
                    ShellHistoryMode::Project(
                        self.state.paths.history_dir().join(format!("proj-{safe}.txt")),
                    )
                } else {
                    ShellHistoryMode::Session
                }
            }
            _ => ShellHistoryMode::Session,
        }
    }

    fn default_terminal_cwd(&self) -> PathBuf {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| self.state.paths.data_dir.clone())
    }

    fn default_request(&self) -> Result<OpenEmbeddedTerminal, String> {
        let shell = if self.state.settings.default_shell.is_empty() {
            "powershell"
        } else {
            &self.state.settings.default_shell
        };
        let cwd = self.default_terminal_cwd();
        let mut spec = build_shell_launch(shell, Some(&cwd), None, &HashMap::new())?;
        let history_mode = self.shell_history_mode(None);
        apply_shell_history_isolation(&mut spec, shell, &history_mode);
        Ok(OpenEmbeddedTerminal {
            project_id: String::new(),
            title: "Shell".into(),
            cli_tool: String::new(),
            spec,
            herdr_address: None,
        })
    }

    pub fn init_herdr(&mut self, cx: &mut Context<Self>) {
        let worker = cx.background_executor().spawn(async {
            let bin = herdr_bridge::find_herdr_core();
            let (server, terminals) = herdr_bridge::refresh_herdr_snapshot(bin.as_deref());
            (bin, server, terminals)
        });
        cx.spawn(async move |this, cx| {
            let (bin, server, terminals) = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.workspace.herdr_bin = bin;
                this.workspace.herdr_server = server;
                this.workspace.herdr_terminals = terminals;
                this.sync_herdr_tab_statuses(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_herdr(&mut self, cx: &mut Context<Self>) {
        let bin = self.workspace.herdr_bin.clone();
        if bin.is_none() {
            return;
        }
        let worker = cx
            .background_executor()
            .spawn(async move { herdr_bridge::refresh_herdr_snapshot(bin.as_deref()) });
        cx.spawn(async move |this, cx| {
            let (server, terminals) = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.workspace.herdr_server = server;
                this.workspace.herdr_terminals = terminals;
                this.sync_herdr_tab_statuses(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn redetect_herdr(&mut self, cx: &mut Context<Self>) {
        self.init_herdr(cx);
        self.message(Ok("正在检测本机 Herdr Core 状态…".into()), cx);
    }

    pub fn has_herdr_tabs(&self, cx: &Context<Self>) -> bool {
        self.workspace
            .tabs
            .values()
            .any(|e| e.view.read(cx).request.herdr_address.is_some())
    }

    pub fn is_herdr_address_attached(&self, address: &str, cx: &Context<Self>) -> bool {
        self.workspace.tabs.values().any(|e| {
            e.view
                .read(cx)
                .request
                .herdr_address
                .as_deref()
                == Some(address)
        })
    }

    fn sync_herdr_tab_statuses(&mut self, cx: &mut Context<Self>) {
        let by_addr: HashMap<&str, AgentStatus> = self
            .workspace
            .herdr_terminals
            .iter()
            .map(|t| {
                (
                    t.address.as_str(),
                    herdr_bridge::map_herdr_status(&t.state, t.status.as_deref()),
                )
            })
            .collect();
        let updates: Vec<(Entity<TerminalView>, AgentStatus)> = self
            .workspace
            .tabs
            .values()
            .filter_map(|entry| {
                let addr = entry.view.read(cx).request.herdr_address.clone()?;
                let status = by_addr.get(addr.as_str()).copied()?;
                Some((entry.view.clone(), status))
            })
            .collect();
        for (view, status) in updates {
            view.update(cx, |v, cx| v.sync_herdr_status(status, cx));
        }
    }

    pub fn launch_in_herdr(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(project) = self.state.project(id).cloned() else {
            return;
        };
        let bin = self
            .workspace
            .herdr_bin
            .clone()
            .or_else(herdr_bridge::find_herdr_core);
        let Some(bin) = bin else {
            self.message(
                Err("未检测到 herdr-core，请先安装或将其加入系统 PATH".into()),
                cx,
            );
            return;
        };
        self.workspace.herdr_bin = Some(bin.clone());

        let tab = match crate::state::external_tab(&project, &self.state.groups, &self.state.settings)
        {
            Ok(tab) => tab,
            Err(e) => {
                self.message(Err(e), cx);
                return;
            }
        };
        let mut spec = match build_shell_launch(
            &tab.shell,
            tab.cwd.as_deref(),
            tab.startup_cmd.as_deref(),
            &tab.env_vars,
        ) {
            Ok(mut spec) => {
                let history_mode = self.shell_history_mode(Some(&project.id));
                apply_shell_history_isolation(&mut spec, &tab.shell, &history_mode);
                spec
            }
            Err(e) => {
                self.message(Err(e), cx);
                return;
            }
        };
        // Reserve a deterministic TabId up front so concurrent Herdr launches never collide on Hook tab IDs.
        let reserved_tab = TabId(self.workspace.id());
        if let Some(server) = &self.workspace.hook_server {
            server.inject_env(reserved_tab, &mut spec.env);
        }
        let cwd = tab.cwd.clone();
        let project_id = project.id.clone();
        let project_name = project.name.clone();
        let project_cli_tool = project.cli_tool.clone();
        self.message(
            Ok(format!("正在通过 Herdr Core 启动「{project_name}」…")),
            cx,
        );

        let label = project_name.clone();
        let worker_bin = bin.clone();
        let worker_cwd = cwd.clone();
        let worker = cx.background_executor().spawn(async move {
            herdr_bridge::spawn_herdr_terminal(
                &worker_bin,
                worker_cwd.as_deref(),
                &spec,
                Some(&label),
            )
        });
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(address) => {
                    let attach_spec =
                        herdr_bridge::build_attach_spec(&bin, &address, cwd.clone());
                    this.open_embedded_with_id(
                        reserved_tab,
                        OpenEmbeddedTerminal {
                            project_id,
                            title: project_name,
                            cli_tool: project_cli_tool,
                            spec: attach_spec,
                            herdr_address: Some(address.clone()),
                        },
                        cx,
                    );
                    this.message(Ok(format!("已启动 Herdr 编排会话 ({address})")), cx);
                    this.refresh_herdr(cx);
                }
                Err(err) => {
                    this.message(Err(err), cx);
                }
            });
        })
        .detach();
    }

    pub fn attach_herdr_terminal(
        &mut self,
        info: HerdrTerminalInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((&existing_tab, _)) = self.workspace.tabs.iter().find(|(_, entry)| {
            entry.view.read(cx).request.herdr_address.as_deref() == Some(info.address.as_str())
        }) {
            self.workspace.maximized = None;
            self.activate_terminal(existing_tab, window, cx);
            return;
        }
        let Some(bin) = self
            .workspace
            .herdr_bin
            .clone()
            .or_else(herdr_bridge::find_herdr_core)
        else {
            self.message(Err("未检测到 herdr-core".into()), cx);
            return;
        };
        self.workspace.herdr_bin = Some(bin.clone());
        let cwd = info.cwd.as_ref().map(PathBuf::from);
        let short_agent = herdr_bridge::short_agent_label(&info.agent);
        let folder = cwd
            .as_deref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("");
        let title = if !folder.is_empty() && !short_agent.is_empty() {
            format!("{short_agent} · {folder}")
        } else if !short_agent.is_empty() {
            short_agent
        } else {
            info.address.clone()
        };
        let attach_spec = herdr_bridge::build_attach_spec(&bin, &info.address, cwd);
        self.open_embedded(
            OpenEmbeddedTerminal {
                project_id: String::new(),
                title,
                cli_tool: info.agent.clone(),
                spec: attach_spec,
                herdr_address: Some(info.address.clone()),
            },
            cx,
        );
        self.message(Ok(format!("已接入 Herdr 会话 ({})", info.address)), cx);
    }

    pub fn attach_herdr_terminal_in_split(
        &mut self,
        info: HerdrTerminalInfo,
        axis: SplitAxis,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((&existing_tab, _)) = self.workspace.tabs.iter().find(|(_, entry)| {
            entry.view.read(cx).request.herdr_address.as_deref() == Some(info.address.as_str())
        }) {
            let focused_pane = self.workspace.layout.focused_pane();
            let in_focused_with_siblings = self
                .workspace
                .layout
                .root()
                .tabs(focused_pane)
                .is_some_and(|tabs| tabs.len() > 1 && tabs.contains(&existing_tab));
            if in_focused_with_siblings {
                let edge = if axis == SplitAxis::Horizontal {
                    DropEdge::Right
                } else {
                    DropEdge::Bottom
                };
                self.split_existing_tab(existing_tab, focused_pane, edge, cx);
                return;
            }
            self.workspace.maximized = None;
            self.activate_terminal(existing_tab, window, cx);
            return;
        }
        if !self.workspace.tabs.is_empty() {
            let split = SplitId(self.workspace.id());
            let pane = PaneId(self.workspace.id());
            if self.workspace.layout.split_pane(axis, split, pane).is_ok() {
                let _ = self.workspace.layout.focus_pane(pane);
                self.workspace.maximized = None;
            }
        }
        self.attach_herdr_terminal(info, window, cx);
    }

    pub fn kill_herdr_tab(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let addr = self
            .workspace
            .tabs
            .get(&tab)
            .and_then(|e| e.view.read(cx).request.herdr_address.clone());
        self.close_terminal(tab, cx);
        if let Some(addr) = addr {
            self.kill_herdr_address(addr, cx);
        }
    }

    pub fn kill_herdr_address(&mut self, addr: String, cx: &mut Context<Self>) {
        // Also detach any open tab currently viewing this Herdr address.
        let matching_tabs: Vec<TabId> = self
            .workspace
            .tabs
            .iter()
            .filter_map(|(&tab_id, entry)| {
                (entry.view.read(cx).request.herdr_address.as_deref() == Some(addr.as_str()))
                    .then_some(tab_id)
            })
            .collect();
        for tab_id in matching_tabs {
            self.close_terminal(tab_id, cx);
        }
        let Some(bin) = self.workspace.herdr_bin.clone() else {
            return;
        };
        let kill_addr = addr.clone();
        let worker = cx
            .background_executor()
            .spawn(async move { herdr_bridge::kill_herdr_terminal(&bin, &kill_addr) });
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.message(
                    result.map(|()| format!("已终止 Herdr 进程 ({addr})")),
                    cx,
                );
                this.refresh_herdr(cx);
            });
        })
        .detach();
    }

    pub fn render_herdr_context_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.workspace.herdr_menu.as_ref()?.clone();
        let t = self.t();
        let teal: Hsla = rgb(0x14b8a6).into();
        let amber: Hsla = rgb(0xf59e0b).into();
        let cyan: Hsla = rgb(0x22d3ee).into();
        let term = menu.term;
        let addr = term.address.clone();
        let cwd = term.cwd.clone();

        let mut items = div()
            .id("herdr-context-menu")
            .w(px(216.))
            .p(px(5.))
            .rounded(px(11.))
            .bg(t.surface)
            .border_1()
            .border_color(t.border_strong)
            .shadow_lg()
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.workspace.herdr_menu = None;
                cx.notify();
            }));

        let attach_term = term.clone();
        items = items.child(
            button("herdr-menu-attach", "", ButtonStyle::Ghost, t)
                .w_full()
                .justify_start()
                .h(px(29.))
                .px(px(8.))
                .gap(px(9.))
                .rounded(px(7.))
                .text_color(t.text_secondary)
                .child(icon(Icon::Play, 13.5, teal))
                .child("接入到标签页")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.workspace.herdr_menu = None;
                    this.attach_herdr_terminal(attach_term.clone(), window, cx);
                })),
        );

        if !self.workspace.tabs.is_empty() {
            let split_term = term.clone();
            items = items.child(
                button("herdr-menu-attach-split", "", ButtonStyle::Ghost, t)
                    .w_full()
                    .justify_start()
                    .h(px(29.))
                    .px(px(8.))
                    .gap(px(9.))
                    .rounded(px(7.))
                    .text_color(t.text_secondary)
                    .child(icon(Icon::SplitHorizontal, 13.5, teal))
                    .child("在右侧分屏中接入")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.workspace.herdr_menu = None;
                        this.attach_herdr_terminal_in_split(
                            split_term.clone(),
                            SplitAxis::Horizontal,
                            window,
                            cx,
                        );
                    })),
            );
        }

        let copy_addr = addr.clone();
        items = items.child(
            button("herdr-menu-copy-addr", "", ButtonStyle::Ghost, t)
                .w_full()
                .justify_start()
                .h(px(29.))
                .px(px(8.))
                .gap(px(9.))
                .rounded(px(7.))
                .text_color(t.text_secondary)
                .child(icon(Icon::Copy, 13.5, cyan))
                .child(format!("复制会话地址 ({addr})"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.workspace.herdr_menu = None;
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_addr.clone()));
                    this.message(Ok(format!("已复制 Herdr 地址 {copy_addr}")), cx);
                })),
        );

        if let Some(dir) = cwd.filter(|s| !s.trim().is_empty()) {
            items = items.child(
                button("herdr-menu-explorer", "", ButtonStyle::Ghost, t)
                    .w_full()
                    .justify_start()
                    .h(px(29.))
                    .px(px(8.))
                    .gap(px(9.))
                    .rounded(px(7.))
                    .text_color(t.text_secondary)
                    .child(icon(Icon::FolderSearch, 13.5, amber))
                    .child("在资源管理器中打开")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.workspace.herdr_menu = None;
                        this.open_explorer(PathBuf::from(&dir), cx);
                    })),
            );
        }

        let kill_addr = addr.clone();
        items = items.child(
            div()
                .pt(px(4.))
                .mt(px(4.))
                .border_t_1()
                .border_color(t.border_subtle)
                .child(
                    button("herdr-menu-kill", "", ButtonStyle::Danger, t)
                        .w_full()
                        .justify_start()
                        .h(px(29.))
                        .px(px(8.))
                        .gap(px(9.))
                        .rounded(px(7.))
                        .text_color(t.danger)
                        .child(icon(Icon::Trash, 13.5, t.danger))
                        .child("终止 Herdr 进程 (hc kill)")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.workspace.herdr_menu = None;
                            this.kill_herdr_address(kill_addr.clone(), cx);
                        })),
                ),
        );

        Some(
            deferred(
                anchored()
                    .position(menu.position)
                    .snap_to_window()
                    .child(items),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    pub fn update_herdr_core_action(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.workspace.herdr_update_state,
            HerdrUpdateState::Updating
        ) {
            return;
        }
        let Some(bin) = self
            .workspace
            .herdr_bin
            .clone()
            .or_else(herdr_bridge::find_herdr_core)
        else {
            self.message(Err("未检测到 herdr-core".into()), cx);
            return;
        };
        self.workspace.herdr_bin = Some(bin.clone());
        self.workspace.herdr_update_state = HerdrUpdateState::Updating;
        self.message(
            Ok("正在热更新 Herdr Core（运行中的后台终端不受影响）…".into()),
            cx,
        );
        cx.notify();
        let worker = cx
            .background_executor()
            .spawn(async move { herdr_bridge::update_herdr_core(&bin) });
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(msg) => {
                        this.workspace.herdr_update_state = HerdrUpdateState::Done(msg.clone());
                        this.message(Ok(msg), cx);
                    }
                    Err(err) => {
                        this.workspace.herdr_update_state = HerdrUpdateState::Error(err.clone());
                        this.message(Err(err), cx);
                    }
                }
                this.refresh_herdr(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn new_terminal(&mut self, cx: &mut Context<Self>) {
        match self.default_request() {
            Ok(mut request) => {
                if let Some(tab) = self
                    .workspace
                    .active()
                    .and_then(|id| self.workspace.tabs.get(&id))
                {
                    request.spec.cwd = tab.view.read(cx).request.spec.cwd.clone();
                }
                self.open_embedded(request, cx);
            }
            Err(error) => self.message(Err(error), cx),
        }
    }

    pub fn close_terminal(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let _ = self.workspace.layout.close_tab(tab);
        if let Some(entry) = self.workspace.tabs.remove(&tab) {
            entry.view.update(cx, |this, _| this.shutdown());
        }
        if self.workspace.subagent_drawer_tab == Some(tab) {
            self.workspace.subagent_drawer_tab = None;
        }
        if self.workspace.tab_menu.is_some_and(|m| m.tab == tab) {
            self.workspace.tab_menu = None;
        }
        if self
            .workspace
            .pane_menu
            .is_some_and(|m| !self.workspace.layout.root().contains_pane(m.pane))
        {
            self.workspace.pane_menu = None;
        }
        if self
            .workspace
            .maximized
            .is_some_and(|p| !self.workspace.layout.root().contains_pane(p))
        {
            self.workspace.maximized = None;
        }
        self.sync_active_tab_flags(cx);
        self.sync_running(cx);
        self.restore_terminal_focus(cx);
        cx.notify();
    }

    fn restart_terminal(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let Some(entry) = self.workspace.tabs.get(&tab) else {
            return;
        };
        let request = entry.view.read(cx).request.clone();
        let _ = self.workspace.layout.activate_tab(tab);
        self.open_embedded(request, cx);
        self.close_terminal(tab, cx);
    }

    fn external_terminal(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let Some(entry) = self.workspace.tabs.get(&tab) else {
            return;
        };
        let request = entry.view.read(cx).request.clone();
        if !request.project_id.is_empty() && self.state.project(&request.project_id).is_some() {
            self.launch(&request.project_id, true, cx);
            return;
        }
        let shell_for_ext = if request.herdr_address.is_some() {
            if self.state.settings.default_shell.is_empty() {
                "powershell".into()
            } else {
                self.state.settings.default_shell.clone()
            }
        } else {
            request.spec.exe
        };
        let tab = ExternalTab {
            title: request.title,
            cwd: request.spec.cwd,
            shell: shell_for_ext,
            startup_cmd: None,
            env_vars: request.spec.env,
        };
        let program = self.state.settings.external_terminal.clone();
        let worker = cx.background_executor().spawn(async move {
            if program == "wt" {
                launch_windows_terminal(&[tab])
            } else {
                launch_external_console(&tab, &program)
            }
        });
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.message(result.map(|()| "已在外部终端打开".into()), cx)
            });
        })
        .detach();
    }

    pub fn restore_terminal_focus(&mut self, cx: &mut Context<Self>) {
        self.workspace.focus_pending = true;
        cx.notify();
    }

    fn activate_terminal(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.workspace.layout.activate_tab(tab);
        self.sync_active_tab_flags(cx);
        if let Some(entry) = self.workspace.tabs.get(&tab) {
            window.focus(&entry.view.read(cx).focus);
            let id = &entry.view.read(cx).request.project_id;
            if !id.is_empty() {
                self.state.selected = Some(id.clone());
            }
        }
        cx.notify();
    }

    pub fn focus_project_terminal(
        &mut self,
        project: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = self
            .workspace
            .tabs
            .iter()
            .filter(|(_, entry)| {
                let view = entry.view.read(cx);
                view.request.project_id == project && view.running()
            })
            .map(|(id, _)| *id)
            .min();
        if let Some(tab) = tab {
            self.workspace.maximized = None;
            self.activate_terminal(tab, window, cx);
        }
    }

    fn split_existing_tab(
        &mut self,
        tab: TabId,
        target_pane: PaneId,
        edge: DropEdge,
        cx: &mut Context<Self>,
    ) {
        let split_id = SplitId(self.workspace.id());
        let new_pane = PaneId(self.workspace.id());
        if let Ok(true) = self
            .workspace
            .layout
            .split_existing_tab_to_edge(tab, target_pane, edge, split_id, new_pane)
        {
            self.workspace.maximized = None;
            self.sync_active_tab_flags(cx);
            self.restore_terminal_focus(cx);
            cx.notify();
        }
    }

    fn merge_pane_into_neighbor(&mut self, pane: PaneId, cx: &mut Context<Self>) {
        if let Ok(Some(_)) = self.workspace.layout.unsplit_pane_merge(pane) {
            self.workspace.maximized = None;
            self.workspace.pane_menu = None;
            self.sync_active_tab_flags(cx);
            self.restore_terminal_focus(cx);
            cx.notify();
        }
    }

    fn split_herdr_terminal(&mut self, axis: SplitAxis, cx: &mut Context<Self>) {
        let bin = self
            .workspace
            .herdr_bin
            .clone()
            .or_else(herdr_bridge::find_herdr_core);
        let Some(bin) = bin else {
            self.message(
                Err("未检测到 herdr-core，请先安装或将其加入系统 PATH".into()),
                cx,
            );
            return;
        };
        self.workspace.herdr_bin = Some(bin.clone());

        let source_pane = self.workspace.layout.focused_pane();
        let active_request = self
            .workspace
            .active()
            .and_then(|id| self.workspace.tabs.get(&id))
            .map(|entry| entry.view.read(cx).request.clone());
        let split_shell = if self.state.settings.default_shell.is_empty() {
            "powershell".to_string()
        } else {
            self.state.settings.default_shell.clone()
        };
        let (project_id, cwd, env_vars, label, title) = match active_request {
            Some(active) => {
                let cwd = active.spec.cwd.clone();
                let folder = cwd
                    .as_deref()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let project_label = (!active.project_id.is_empty())
                    .then(|| {
                        self.state
                            .project(&active.project_id)
                            .map(|p| p.name.clone())
                    })
                    .flatten()
                    .or_else(|| folder.clone());
                let title = folder.unwrap_or_else(|| "Shell".into());
                (
                    active.project_id,
                    cwd,
                    active.spec.env,
                    project_label,
                    title,
                )
            }
            None => {
                let cwd = self.default_request().ok().and_then(|r| r.spec.cwd);
                let title = cwd
                    .as_deref()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Shell")
                    .to_string();
                (String::new(), cwd, HashMap::new(), None, title)
            }
        };

        let mut spec = match build_shell_launch(&split_shell, cwd.as_deref(), None, &env_vars) {
            Ok(mut spec) => {
                let pid = (!project_id.is_empty()).then_some(project_id.as_str());
                let history_mode = self.shell_history_mode(pid);
                apply_shell_history_isolation(&mut spec, &split_shell, &history_mode);
                spec
            }
            Err(error) => {
                self.message(Err(error), cx);
                return;
            }
        };
        let reserved_tab = TabId(self.workspace.id());
        if let Some(server) = &self.workspace.hook_server {
            server.inject_env(reserved_tab, &mut spec.env);
        }
        self.message(Ok("正在创建 Herdr 互通分屏…".into()), cx);

        let worker_bin = bin.clone();
        let worker_cwd = cwd.clone();
        let worker = cx.background_executor().spawn(async move {
            herdr_bridge::spawn_herdr_terminal(
                &worker_bin,
                worker_cwd.as_deref(),
                &spec,
                label.as_deref(),
            )
        });
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(address) => {
                    if !this.workspace.tabs.is_empty() {
                        if this.workspace.layout.root().contains_pane(source_pane) {
                            let _ = this.workspace.layout.focus_pane(source_pane);
                        }
                        let split = SplitId(this.workspace.id());
                        let pane = PaneId(this.workspace.id());
                        if this.workspace.layout.split_pane(axis, split, pane).is_ok() {
                            let _ = this.workspace.layout.focus_pane(pane);
                            this.workspace.maximized = None;
                        }
                    }
                    let attach_spec =
                        herdr_bridge::build_attach_spec(&bin, &address, cwd.clone());
                    this.open_embedded_with_id(
                        reserved_tab,
                        OpenEmbeddedTerminal {
                            project_id,
                            title,
                            cli_tool: String::new(),
                            spec: attach_spec,
                            herdr_address: Some(address.clone()),
                        },
                        cx,
                    );
                    this.message(
                        Ok(format!(
                            "已创建 Herdr 互通分屏 ({address})，可与同组会话直接通信"
                        )),
                        cx,
                    );
                    this.refresh_herdr(cx);
                }
                Err(error) => this.message(Err(error), cx),
            });
        })
        .detach();
    }

    fn split_terminal(&mut self, axis: SplitAxis, cx: &mut Context<Self>) {
        if self.workspace.tabs.is_empty() {
            self.new_terminal(cx);
        }
        let active_request = self
            .workspace
            .active()
            .and_then(|id| self.workspace.tabs.get(&id))
            .map(|entry| entry.view.read(cx).request.clone());
        if active_request
            .as_ref()
            .is_some_and(|active| active.herdr_address.is_some())
            && self
                .workspace
                .herdr_bin
                .as_ref()
                .is_some()
        {
            self.split_herdr_terminal(axis, cx);
            return;
        }
        let split = SplitId(self.workspace.id());
        let pane = PaneId(self.workspace.id());
        let request = match active_request {
            Some(active) => {
                let split_shell = if active.herdr_address.is_some() {
                    if self.state.settings.default_shell.is_empty() {
                        "powershell"
                    } else {
                        &self.state.settings.default_shell
                    }
                } else {
                    &active.spec.exe
                };
                build_shell_launch(
                    split_shell,
                    active.spec.cwd.as_deref(),
                    None,
                    &active.spec.env,
                )
                .map(|mut spec| {
                    let pid = (!active.project_id.is_empty()).then_some(active.project_id.as_str());
                    let history_mode = self.shell_history_mode(pid);
                    apply_shell_history_isolation(&mut spec, split_shell, &history_mode);
                    OpenEmbeddedTerminal {
                        project_id: active.project_id,
                        title: active.title,
                        cli_tool: String::new(),
                        spec,
                        herdr_address: None,
                    }
                })
            }
            None => self.default_request(),
        };
        match request {
            Ok(request) => {
                if self.workspace.layout.split_pane(axis, split, pane).is_ok() {
                    let _ = self.workspace.layout.focus_pane(pane);
                    self.workspace.maximized = None;
                    self.open_embedded(request, cx);
                }
            }
            Err(error) => self.message(Err(error), cx),
        }
    }

    pub fn drag_workspace_split(&mut self, point: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(drag) = self.workspace.dragging {
            let ratio = match drag.axis {
                SplitAxis::Horizontal => {
                    f32::from(point.x - drag.bounds.left()) / f32::from(drag.bounds.size.width)
                }
                SplitAxis::Vertical => {
                    f32::from(point.y - drag.bounds.top()) / f32::from(drag.bounds.size.height)
                }
            };
            if ratio.is_finite() {
                let _ = self.workspace.layout.set_split_ratio(drag.split, ratio);
                cx.notify();
            }
        }
    }

    pub fn finish_workspace_drag(&mut self) {
        self.workspace.dragging = None;
        self.workspace.tab_drop = None;
    }

    fn zoom_terminal(&mut self, delta: Option<f32>, cx: &mut Context<Self>) {
        self.workspace.zoom = delta.map(|delta| self.workspace.zoom + delta).unwrap_or(0.);
        self.workspace.zoom = self.workspace.zoom.clamp(
            8. - self.state.settings.terminal_font_size,
            40. - self.state.settings.terminal_font_size,
        );
        cx.notify();
    }

    pub fn workspace_new_action(
        &mut self,
        _: &NewTerminal,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_none() {
            self.new_terminal(cx);
        }
    }
    pub fn workspace_close_action(
        &mut self,
        _: &CloseTerminal,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_none() {
            if let Some(tab) = self.workspace.active() {
                self.close_terminal(tab, cx);
            }
        }
    }
    pub fn workspace_next_action(
        &mut self,
        _: &NextTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_none() {
            if let Ok(Some(tab)) = self.workspace.layout.next_tab() {
                self.activate_terminal(tab, window, cx);
            }
        }
    }
    pub fn workspace_previous_action(
        &mut self,
        _: &PreviousTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_none() {
            if let Ok(Some(tab)) = self.workspace.layout.prev_tab() {
                self.activate_terminal(tab, window, cx);
            }
        }
    }
    pub fn workspace_right_action(
        &mut self,
        _: &SplitRight,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_none() {
            self.split_terminal(SplitAxis::Horizontal, cx);
        }
    }
    pub fn workspace_down_action(&mut self, _: &SplitDown, _: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_none() {
            self.split_terminal(SplitAxis::Vertical, cx);
        }
    }
    pub fn workspace_sidebar_action(
        &mut self,
        _: &ToggleSidebar,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar_hidden = !self.sidebar_hidden;
        cx.notify();
    }
    pub fn workspace_zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_none() {
            self.zoom_terminal(Some(1.), cx);
        }
    }
    pub fn workspace_zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_none() {
            self.zoom_terminal(Some(-1.), cx);
        }
    }
    pub fn workspace_zoom_reset(&mut self, _: &ZoomReset, _: &mut Window, cx: &mut Context<Self>) {
        if self.modal.is_none() {
            self.zoom_terminal(None, cx);
        }
    }
    pub fn workspace_select_tab_action(
        &mut self,
        action: &SelectTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_some() {
            return;
        }
        let pane = self.workspace.layout.focused_pane();
        if let Some(tab) = self
            .workspace
            .layout
            .root()
            .tabs(pane)
            .and_then(|tabs| tabs.get(action.index).copied())
        {
            self.activate_terminal(tab, window, cx);
        }
    }
    pub fn workspace_find_action(
        &mut self,
        _: &FindInTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_some() || self.workspace.tabs.is_empty() {
            return;
        }
        self.open_terminal_find(window, cx);
    }
    pub fn open_terminal_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.t();
        if self.workspace.find_input.is_none() {
            let input = cx.new(|cx| TextInput::new_borderless("", "查找终端输出…", t, cx));
            let sub = cx.observe(&input, |this, input, cx| {
                let query = input.read(cx).value().to_string();
                this.apply_terminal_find(&query, cx);
            });
            self.workspace.find_input = Some(input);
            self.workspace._find_sub = Some(sub);
        }
        self.workspace.find_open = true;
        if let Some(input) = &self.workspace.find_input {
            input.update(cx, |i, cx| {
                i.theme = t;
                cx.notify();
            });
            window.focus(&input.read(cx).focus);
            let query = input.read(cx).value().to_string();
            if !query.is_empty() {
                self.apply_terminal_find(&query, cx);
            }
        }
        cx.notify();
    }
    pub fn close_terminal_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.workspace.find_open {
            return;
        }
        self.workspace.find_open = false;
        for entry in self.workspace.tabs.values() {
            entry.view.update(cx, |v, cx| v.clear_search(cx));
        }
        if let Some(entry) = self
            .workspace
            .active()
            .and_then(|id| self.workspace.tabs.get(&id))
        {
            window.focus(&entry.view.read(cx).focus);
        }
        cx.notify();
    }
    pub fn step_terminal_find(&mut self, delta: i32, cx: &mut Context<Self>) {
        if let Some(entry) = self
            .workspace
            .active()
            .and_then(|id| self.workspace.tabs.get(&id))
        {
            entry.view.update(cx, |v, cx| v.step_search(delta, cx));
        }
        cx.notify();
    }
    fn apply_terminal_find(&mut self, query: &str, cx: &mut Context<Self>) {
        if let Some(entry) = self
            .workspace
            .active()
            .and_then(|id| self.workspace.tabs.get(&id))
        {
            entry.view.update(cx, |v, cx| v.set_search_query(query, cx));
        }
        cx.notify();
    }

    fn cached_git_branch(&mut self, cwd: &Path) -> Option<String> {
        if !self.state.settings.show_git_branch {
            return None;
        }
        if let Some(cached) = self.workspace.cwd_git_cache.get(cwd) {
            return cached.clone();
        }
        let branch = read_git_branch(cwd);
        if self.workspace.cwd_git_cache.len() > 64 {
            self.workspace.cwd_git_cache.clear();
        }
        self.workspace
            .cwd_git_cache
            .insert(cwd.to_path_buf(), branch.clone());
        branch
    }

    fn render_pane(&mut self, node: &PaneNode, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let t = self.t();
        let settings = self.active_settings().clone();
        let term_colors = resolve_terminal_colors(&settings, t);
        let wallpaper = self.resolve_wallpaper_path(&settings);
        let pane_wallpaper = if settings.bg_fill_workspace {
            None
        } else {
            wallpaper.clone()
        };
        let transparent_bg = wallpaper.is_some();

        match node {
            PaneNode::Leaf {
                pane_id,
                tabs,
                active_tab,
            } => {
                let pane = *pane_id;
                let focused = self.workspace.layout.focused_pane() == pane;
                let compact = width < 360.;
                let multi_pane = self.workspace.layout.root().leaf_count() > 1;
                let mut tab_bar = div()
                    .id(("tabs", pane.0))
                    .min_w_0()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .overflow_x_scroll()
                    .drag_over::<TabDrag>(move |s, _, _, _| {
                        s.bg(t.accent.opacity(0.08)).rounded(px(8.))
                    })
                    .on_drop(cx.listener(move |this, drag: &TabDrag, _, cx| {
                        this.workspace.tab_drop = None;
                        if drag.source_pane != pane {
                            let _ = this.workspace.layout.move_tab_to_pane(drag.tab, pane);
                            this.sync_active_tab_flags(cx);
                            this.restore_terminal_focus(cx);
                            cx.notify();
                        }
                    }));

                for tab in tabs {
                    let tab = *tab;
                    let Some(entry) = self.workspace.tabs.get(&tab) else {
                        continue;
                    };
                    let view = entry.view.read(cx);
                    let running = view.running();
                    let agent_status = view.agent.status;
                    let active_subs = view.agent.active_subagents();
                    let title = display_tab_title(&view.request.title, view.title.as_deref());
                    let tooltip_title = title.clone();
                    let tooltip_cwd = view
                        .request
                        .spec
                        .cwd
                        .as_ref()
                        .map(|cwd| cwd.to_string_lossy().into_owned());
                    let tooltip_status = (agent_status != AgentStatus::Idle).then_some(agent_status);
                    let herdr_address = view.request.herdr_address.clone();
                    let tooltip_herdr = herdr_address.clone();
                    let tab_cli_tool = self
                        .state
                        .project(&view.request.project_id)
                        .map(|p| p.cli_tool.clone())
                        .unwrap_or_else(|| {
                            if !view.request.cli_tool.is_empty() {
                                view.request.cli_tool.clone()
                            } else if herdr_address.is_some() {
                                title
                                    .split('·')
                                    .next()
                                    .unwrap_or(&title)
                                    .trim()
                                    .to_owned()
                            } else {
                                String::new()
                            }
                        });

                    let dot_color: Hsla = if !running {
                        if agent_status == AgentStatus::Failed {
                            t.danger
                        } else {
                            t.muted
                        }
                    } else {
                        match agent_status {
                            AgentStatus::Idle => t.green,
                            other => rgb(other.color_hex()).into(),
                        }
                    };
                    let is_active = *active_tab == Some(tab);
                    let attention_ring = !is_active && agent_status == AgentStatus::Attention;
                    let drag_payload = TabDrag {
                        tab,
                        source_pane: pane,
                        title: title.clone(),
                        cli_tool: tab_cli_tool.clone(),
                        theme: t,
                    };

                    let tab_group: gpui::SharedString = format!("tab-pill-{}", tab.0).into();
                    tab_bar = tab_bar.child(
                        div()
                            .id(("tab", tab.0))
                            .group(tab_group.clone())
                            .h(px(27.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .px(px(10.))
                            .max_w(px(230.))
                            .min_w(px(76.))
                            .flex_shrink_0()
                            .rounded_full()
                            .border_1()
                            .border_color(if is_active {
                                t.border_strong.opacity(0.8)
                            } else if attention_ring {
                                rgb(AgentStatus::Attention.color_hex()).into()
                            } else {
                                t.border_subtle.opacity(0.65)
                            })
                            .bg(if is_active {
                                t.surface
                            } else {
                                t.surface.opacity(0.32)
                            })
                            .when(compact, |s| s.px(px(7.)).gap(px(4.)))
                            .text_color(if is_active { t.text } else { t.muted })
                            .when(is_active, |s| s.font_weight(FontWeight::MEDIUM))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_hover).text_color(t.text))
                            .tooltip(move |_, cx| {
                                let tooltip_title = tooltip_title.clone();
                                let tooltip_cwd = tooltip_cwd.clone();
                                let tooltip_herdr = tooltip_herdr.clone();
                                cx.new(move |_| TabTooltip {
                                    title: tooltip_title,
                                    cwd: tooltip_cwd,
                                    status: tooltip_status,
                                    herdr_address: tooltip_herdr,
                                    theme: t,
                                })
                                .into()
                            })
                            .on_drag(drag_payload, |drag, _, _, cx| cx.new(|_| drag.clone()))
                            .drag_over::<TabDrag>(move |s, _, _, _| {
                                s.border_color(t.accent).bg(t.accent.opacity(0.14))
                            })
                            .on_drop(cx.listener(move |this, drag: &TabDrag, _, cx| {
                                this.workspace.tab_drop = None;
                                if drag.source_pane == pane {
                                    let _ = this
                                        .workspace
                                        .layout
                                        .reorder_tab_in_pane(pane, drag.tab, tab);
                                } else {
                                    let _ = this.workspace.layout.move_tab_to_pane(drag.tab, pane);
                                }
                                this.sync_active_tab_flags(cx);
                                this.restore_terminal_focus(cx);
                                cx.notify();
                            }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.workspace.tab_menu = None;
                                this.activate_terminal(tab, window, cx)
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                    this.workspace.tab_menu = Some(TabMenu {
                                        tab,
                                        pane,
                                        position: event.position,
                                    });
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            )
                            .when(!compact, |s| {
                                // Upstream halo status dot: soft translucent aura wrapping 6px core dot.
                                s.child(
                                    div()
                                        .w(px(10.))
                                        .h(px(10.))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .bg(dot_color.opacity(if running { 0.22 } else { 0.0 }))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            div()
                                                .w(px(6.))
                                                .h(px(6.))
                                                .rounded_full()
                                                .bg(dot_color),
                                        ),
                                )
                            })
                            .child(cli_brand_logo(&tab_cli_tool, 15., t))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(px(11.5))
                                    .child(title),
                            )
                            .when_some(herdr_address.clone().filter(|_| width >= 220.), |s, addr| {
                                let teal: Hsla = rgb(0x14b8a6).into();
                                s.child(
                                    div()
                                        .h(px(16.))
                                        .px(px(5.))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .bg(teal.opacity(0.15))
                                        .border_1()
                                        .border_color(teal.opacity(0.38))
                                        .flex()
                                        .items_center()
                                        .font_family("Cascadia Mono")
                                        .text_size(px(9.))
                                        .text_color(teal)
                                        .child(addr),
                                )
                            })
                            .when(active_subs > 0 && !compact, |s| {
                                let purple: Hsla = rgb(0xa78bfa).into();
                                s.child(
                                    div()
                                        .id(("tab-subagents", tab.0))
                                        .h(px(17.))
                                        .px(px(5.))
                                        .rounded_full()
                                        .bg(purple.opacity(0.18))
                                        .border_1()
                                        .border_color(purple.opacity(0.45))
                                        .flex()
                                        .items_center()
                                        .gap(px(2.))
                                        .text_size(px(9.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(purple)
                                        .child(icon(Icon::Zap, 9., purple))
                                        .child(format!("{active_subs}"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.workspace.subagent_drawer_tab =
                                                if this.workspace.subagent_drawer_tab == Some(tab) {
                                                    None
                                                } else {
                                                    Some(tab)
                                                };
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                // Upstream restraint: hide close X on inactive tabs until hovered.
                                icon_button(
                                    format!("close-tab-{}", tab.0),
                                    Icon::X,
                                    if herdr_address.is_some() {
                                        "断开视图（Herdr 后台继续运行）"
                                    } else {
                                        "关闭终端"
                                    },
                                    t,
                                )
                                    .w(px(17.))
                                    .h(px(17.))
                                    .rounded_full()
                                    .opacity(if is_active { 0.72 } else { 0.0 })
                                    .group_hover(tab_group, |s| s.opacity(1.0))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.close_terminal(tab, cx);
                                    })),
                            ),
                    );
                }

                let pane_active_is_herdr = active_tab
                    .and_then(|tab| self.workspace.tabs.get(&tab))
                    .is_some_and(|entry| entry.view.read(cx).request.herdr_address.is_some());
                let menu_open_here = self
                    .workspace
                    .pane_menu
                    .is_some_and(|m| m.pane == pane);
                let btn_size = if compact { px(22.) } else { px(25.) };

                let mut tools = div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .flex_shrink_0()
                    .when(multi_pane && !focused && !menu_open_here, |s| {
                        s.opacity(0.46).hover(|h| h.opacity(1.0))
                    })
                    .child(
                        icon_button(
                            format!("pane-{}-new", pane.0),
                            Icon::Plus,
                            "新建终端标签 (Ctrl+Shift+T)",
                            t,
                        )
                        .w(btn_size)
                        .h(btn_size)
                        .rounded(px(7.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.workspace.pane_menu = None;
                            let _ = this.workspace.layout.focus_pane(pane);
                            this.new_terminal(cx);
                        })),
                    );
                if multi_pane {
                    tools = tools.child(
                        icon_button(
                            format!("pane-{}-maximize", pane.0),
                            if self.workspace.maximized == Some(pane) {
                                Icon::Minimize
                            } else {
                                Icon::Maximize
                            },
                            if self.workspace.maximized == Some(pane) {
                                "还原分屏布局"
                            } else {
                                "最大化此窗格"
                            },
                            t,
                        )
                        .w(btn_size)
                        .h(btn_size)
                        .rounded(px(7.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.workspace.pane_menu = None;
                            let _ = this.workspace.layout.focus_pane(pane);
                            this.workspace.maximized =
                                if this.workspace.maximized == Some(pane) {
                                    None
                                } else {
                                    Some(pane)
                                };
                            this.restore_terminal_focus(cx);
                            cx.notify();
                        })),
                    );
                } else {
                    tools = tools.child(
                        icon_button(
                            format!("pane-{}-right", pane.0),
                            Icon::SplitHorizontal,
                            if pane_active_is_herdr {
                                "向右新建 Herdr 互通分屏 (Ctrl+\\)"
                            } else {
                                "向右分屏 (Ctrl+\\，或拖拽标签到边缘)"
                            },
                            t,
                        )
                        .w(btn_size)
                        .h(btn_size)
                        .rounded(px(7.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.workspace.pane_menu = None;
                            let _ = this.workspace.layout.focus_pane(pane);
                            this.split_terminal(SplitAxis::Horizontal, cx);
                        })),
                    );
                }
                tools = tools.child(
                    icon_button(
                        format!("pane-{}-more", pane.0),
                        Icon::MoreHorizontal,
                        if menu_open_here { "" } else { "更多窗格操作" },
                        t,
                    )
                    .w(btn_size)
                    .h(btn_size)
                    .rounded(px(7.))
                    .when(menu_open_here, |s| {
                        s.bg(t.accent.opacity(0.16))
                            .border_1()
                            .border_color(t.accent.opacity(0.35))
                    })
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        let _ = this.workspace.layout.focus_pane(pane);
                        if this.workspace.pane_menu.is_some_and(|m| m.pane == pane) {
                            this.workspace.pane_menu = None;
                        } else {
                            let pos = event.position();
                            this.workspace.pane_menu = Some(PaneMenu {
                                pane,
                                position: point(
                                    (pos.x - px(216.)).max(px(10.)),
                                    pos.y + px(18.),
                                ),
                            });
                        }
                        cx.notify();
                    })),
                );

                let content = active_tab
                    .and_then(|tab| self.workspace.tabs.get(&tab))
                    .map(|entry| entry.view.clone());
                if let Some(view) = &content {
                    let family = settings.terminal_font_family.clone();
                    let size = (settings.terminal_font_size + self.workspace.zoom).clamp(8., 40.);
                    let line_height = settings.terminal_line_height;
                    let cursor_style = settings.terminal_cursor_style.clone();
                    view.update(cx, |view, _| {
                        view.theme = t;
                        view.term_colors = term_colors;
                        view.font_family = family;
                        view.font_size = size;
                        view.line_height = line_height;
                        view.cursor_style = cursor_style;
                        view.transparent_bg = transparent_bg;
                        view.copy_on_select = settings.copy_on_select;
                        view.right_click_action = settings.right_click_action.clone();
                    });
                }

                let pane_bounds_map = self.workspace.pane_bounds.clone();
                let active_drop_zone = self
                    .workspace
                    .tab_drop
                    .filter(|(p, _)| *p == pane)
                    .map(|(_, z)| z);
                let tabs_count = tabs.len();
                let bg_fit = if settings.bg_fit == "contain" {
                    ObjectFit::Contain
                } else {
                    ObjectFit::Cover
                };
                let bg_opacity = settings.bg_opacity.clamp(0.05, 1.0);
                let bg_darken = settings.bg_darken.clamp(0.0, 0.95);

                div()
                    .id(("pane", pane.0))
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(12.))
                    .bg(if transparent_bg {
                        term_colors.bg.opacity(0.88)
                    } else {
                        term_colors.bg
                    })
                    .border_1()
                    .border_color(if focused && multi_pane {
                        t.accent.opacity(0.48)
                    } else {
                        t.border
                    })
                    .child(
                        div()
                            .h(px(42.))
                            .flex_shrink_0()
                            .px(px(10.))
                            .gap(px(8.))
                            .flex()
                            .items_center()
                            .overflow_hidden()
                            .bg(t.pane_header)
                            .when(self.sidebar_hidden && focused, |s| {
                                s.child(
                                    icon_button(
                                        format!("pane-{}-show-sidebar", pane.0),
                                        Icon::PanelLeftOpen,
                                        "展开侧边栏 (Ctrl+B)",
                                        t,
                                    )
                                    .rounded_full()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.sidebar_hidden = false;
                                        cx.notify();
                                    })),
                                )
                            })
                            .child(tab_bar)
                            .child(tools),
                    )
                    .child(
                        div()
                            .id(("pane-body", pane.0))
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_hidden()
                            .when_some(pane_wallpaper, |s, path| {
                                s.child(
                                    img(path)
                                        .absolute()
                                        .inset_0()
                                        .size_full()
                                        .object_fit(bg_fit)
                                        .opacity(bg_opacity),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .bg(term_colors.bg.opacity(bg_darken)),
                                )
                            })
                            .child(
                                canvas(
                                    |_, _, _| (),
                                    move |bounds, _, _, _| {
                                        if let Ok(mut map) = pane_bounds_map.lock() {
                                            map.insert(pane, bounds);
                                        }
                                    },
                                )
                                .absolute()
                                .size_full(),
                            )
                            .when_some(content, |s, view| {
                                s.child(div().relative().size_full().child(view))
                            })
                            .on_drag_move::<TabDrag>(cx.listener(
                                move |this, event: &gpui::DragMoveEvent<TabDrag>, _, cx| {
                                    let drag = event.drag(cx);
                                    let same_pane = drag.source_pane == pane;
                                    if same_pane && tabs_count <= 1 {
                                        if this.workspace.tab_drop.is_some() {
                                            this.workspace.tab_drop = None;
                                            cx.notify();
                                        }
                                        return;
                                    }
                                    let bounds = event.bounds;
                                    if bounds.contains(&event.event.position) {
                                        let zone = resolve_drop_zone(
                                            event.event.position,
                                            bounds,
                                            same_pane,
                                        );
                                        if this.workspace.tab_drop != Some((pane, zone)) {
                                            this.workspace.tab_drop = Some((pane, zone));
                                            cx.notify();
                                        }
                                    } else if this
                                        .workspace
                                        .tab_drop
                                        .is_some_and(|(p, _)| p == pane)
                                    {
                                        this.workspace.tab_drop = None;
                                        cx.notify();
                                    }
                                },
                            ))
                            .on_drop(cx.listener(move |this, drag: &TabDrag, _, cx| {
                                let zone = this
                                    .workspace
                                    .tab_drop
                                    .filter(|(p, _)| *p == pane)
                                    .map(|(_, z)| z)
                                    .unwrap_or(if drag.source_pane == pane {
                                        TabDropZone::Right
                                    } else {
                                        TabDropZone::Center
                                    });
                                this.workspace.tab_drop = None;
                                match zone.edge() {
                                    Some(edge) => this.split_existing_tab(drag.tab, pane, edge, cx),
                                    None => {
                                        if drag.source_pane != pane {
                                            let _ = this
                                                .workspace
                                                .layout
                                                .move_tab_to_pane(drag.tab, pane);
                                            this.sync_active_tab_flags(cx);
                                            this.restore_terminal_focus(cx);
                                            cx.notify();
                                        }
                                    }
                                }
                            }))
                            .when_some(active_drop_zone, |s, zone| {
                                let overlay = div()
                                    .absolute()
                                    .rounded(px(10.))
                                    .bg(t.accent.opacity(0.18))
                                    .border_2()
                                    .border_color(t.accent)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .px(px(12.))
                                            .py(px(5.))
                                            .rounded_full()
                                            .bg(t.surface)
                                            .border_1()
                                            .border_color(t.accent)
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text)
                                            .child(zone.label()),
                                    );
                                let positioned = match zone {
                                    TabDropZone::Left => overlay
                                        .top(px(6.))
                                        .bottom(px(6.))
                                        .left(px(6.))
                                        .w(relative(0.48)),
                                    TabDropZone::Right => overlay
                                        .top(px(6.))
                                        .bottom(px(6.))
                                        .right(px(6.))
                                        .w(relative(0.48)),
                                    TabDropZone::Top => overlay
                                        .top(px(6.))
                                        .left(px(6.))
                                        .right(px(6.))
                                        .h(relative(0.48)),
                                    TabDropZone::Bottom => overlay
                                        .bottom(px(6.))
                                        .left(px(6.))
                                        .right(px(6.))
                                        .h(relative(0.48)),
                                    TabDropZone::Center => overlay.inset(px(8.)),
                                };
                                s.child(positioned)
                            }),
                    )
                    .into_any_element()
            }
            PaneNode::Split {
                split_id,
                axis,
                ratio,
                first,
                second,
            } => {
                let split = *split_id;
                let axis = *axis;
                let ratio = *ratio;
                let first_width = if axis == SplitAxis::Horizontal {
                    width * ratio
                } else {
                    width
                };
                let second_width = if axis == SplitAxis::Horizontal {
                    (width - first_width - 8.).max(1.)
                } else {
                    width
                };
                let first = self.render_pane(first, first_width, cx);
                let second = self.render_pane(second, second_width, cx);
                let split_bounds = self.workspace.split_bounds.clone();
                let divider = div()
                    .id(("split-divider", split.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .group("split-grab")
                    .when(axis == SplitAxis::Horizontal, |s| {
                        s.w(px(8.))
                            .h_full()
                            .cursor(CursorStyle::ResizeLeftRight)
                            .child(
                                div()
                                    .w(px(2.))
                                    .h(px(28.))
                                    .rounded_full()
                                    .bg(t.border)
                                    .group_hover("split-grab", |s| s.bg(t.accent)),
                            )
                    })
                    .when(axis == SplitAxis::Vertical, |s| {
                        s.h(px(8.))
                            .w_full()
                            .cursor(CursorStyle::ResizeUpDown)
                            .child(
                                div()
                                    .h(px(2.))
                                    .w(px(28.))
                                    .rounded_full()
                                    .bg(t.border)
                                    .group_hover("split-grab", |s| s.bg(t.accent)),
                            )
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            let bounds = this
                                .workspace
                                .split_bounds
                                .lock()
                                .ok()
                                .and_then(|map| map.get(&split).copied());
                            if let Some(bounds) = bounds {
                                this.workspace.dragging = Some(SplitDrag {
                                    split,
                                    axis,
                                    bounds,
                                });
                            }
                            cx.stop_propagation();
                        }),
                    );
                div()
                    .relative()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .when(axis == SplitAxis::Vertical, |s| s.flex_col())
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, _, _| {
                                if let Ok(mut map) = split_bounds.lock() {
                                    map.insert(split, bounds);
                                }
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .min_h_0()
                            .flex_shrink_0()
                            .when(axis == SplitAxis::Horizontal, |s| {
                                s.w(relative(ratio)).h_full()
                            })
                            .when(axis == SplitAxis::Vertical, |s| {
                                s.h(relative(ratio)).w_full()
                            })
                            .child(first),
                    )
                    .child(divider)
                    .child(div().flex_1().min_w_0().min_h_0().child(second))
                    .into_any_element()
            }
        }
    }

    fn render_tab_context_menu(&self, t: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.workspace.tab_menu?;
        let pane_tabs = self
            .workspace
            .layout
            .root()
            .tabs(menu.pane)
            .map(|ts| ts.len())
            .unwrap_or(0);
        let multi_pane = self.workspace.layout.root().leaf_count() > 1;
        let mut items = div()
            .w(px(204.))
            .p(px(5.))
            .bg(t.surface)
            .border_1()
            .border_color(t.border_strong)
            .rounded(px(10.))
            .shadow_lg()
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.workspace.tab_menu = None;
                cx.notify();
            }));

        if pane_tabs > 1 {
            for (id, label, mark, edge) in [
                ("tab-split-right", "向右拆分为分屏", Icon::SplitHorizontal, DropEdge::Right),
                ("tab-split-down", "向下拆分为分屏", Icon::SplitVertical, DropEdge::Bottom),
            ] {
                items = items.child(
                    button(id, "", ButtonStyle::Ghost, t)
                        .w_full()
                        .justify_start()
                        .text_color(t.text_secondary)
                        .child(icon(mark, 13., t.muted))
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.workspace.tab_menu = None;
                            this.split_existing_tab(menu.tab, menu.pane, edge, cx);
                        })),
                );
            }
        }
        if multi_pane {
            items = items.child(
                button("tab-merge-pane", "", ButtonStyle::Ghost, t)
                    .w_full()
                    .justify_start()
                    .text_color(t.text_secondary)
                    .child(icon(Icon::Merge, 13., t.muted))
                    .child("合并到相邻窗格")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.workspace.tab_menu = None;
                        this.merge_pane_into_neighbor(menu.pane, cx);
                    })),
            );
        }
        let is_herdr_tab = self
            .workspace
            .tabs
            .get(&menu.tab)
            .is_some_and(|e| e.view.read(cx).request.herdr_address.is_some());
        let mut menu_rows: Vec<(&str, &str, Icon, bool)> = vec![
            ("tab-find", "查找输出 (Ctrl+Shift+F)", Icon::Search, false),
            ("tab-copy-cwd", "复制工作目录", Icon::Copy, false),
            ("tab-external", "在外部终端打开", Icon::ExternalLink, false),
            (
                "tab-restart",
                if is_herdr_tab {
                    "重新连接 Herdr 视图"
                } else {
                    "重新启动终端"
                },
                Icon::RotateCw,
                false,
            ),
            (
                "tab-close",
                if is_herdr_tab {
                    "断开视图（后台保活）"
                } else {
                    "关闭终端"
                },
                Icon::X,
                !is_herdr_tab,
            ),
        ];
        if is_herdr_tab {
            menu_rows.push(("tab-herdr-kill", "终止 Herdr 进程 (hc kill)", Icon::Trash, true));
        }
        for (id, label, mark, danger) in menu_rows {
            items = items.child(
                button(id, "", ButtonStyle::Ghost, t)
                    .w_full()
                    .justify_start()
                    .text_color(if danger { t.danger } else { t.text_secondary })
                    .child(icon(mark, 13., if danger { t.danger } else { t.muted }))
                    .child(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.workspace.tab_menu = None;
                        match id {
                            "tab-find" => {
                                this.activate_terminal(menu.tab, window, cx);
                                this.open_terminal_find(window, cx);
                            }
                            "tab-copy-cwd" => {
                                if let Some(cwd) = this
                                    .workspace
                                    .tabs
                                    .get(&menu.tab)
                                    .and_then(|e| e.view.read(cx).request.spec.cwd.clone())
                                {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        cwd.to_string_lossy().to_string(),
                                    ));
                                    this.message(Ok("已复制工作目录".into()), cx);
                                }
                            }
                            "tab-external" => this.external_terminal(menu.tab, cx),
                            "tab-restart" => this.restart_terminal(menu.tab, cx),
                            "tab-herdr-kill" => this.kill_herdr_tab(menu.tab, cx),
                            _ => this.close_terminal(menu.tab, cx),
                        }
                    })),
            );
        }
        Some(
            deferred(
                anchored()
                    .position(menu.position)
                    .snap_to_window()
                    .child(items),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    fn render_pane_menu(&self, t: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.workspace.pane_menu?;
        let pane = menu.pane;
        let multi_pane = self.workspace.layout.root().leaf_count() > 1;
        let active_tab = self.workspace.layout.root().active_tab(pane);
        let (is_herdr, active_cwd) = active_tab
            .and_then(|tab| self.workspace.tabs.get(&tab))
            .map(|entry| {
                let v = entry.view.read(cx);
                (v.request.herdr_address.is_some(), v.request.spec.cwd.clone())
            })
            .unwrap_or((false, None));
        let has_herdr_bin = self.workspace.herdr_bin.is_some();
        let teal: Hsla = rgb(0x14b8a6).into();

        let mut items = div()
            .id("pane-actions-menu")
            .w(px(228.))
            .p(px(5.))
            .bg(t.surface)
            .border_1()
            .border_color(t.border_strong)
            .rounded(px(11.))
            .shadow_lg()
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.workspace.pane_menu = None;
                cx.notify();
            }));

        let menu_row = |id: &'static str,
                        mark: Icon,
                        mark_color: Hsla,
                        label: &'static str,
                        shortcut: Option<&'static str>,
                        active_mark: bool| {
            button(id, "", ButtonStyle::Ghost, t)
                .w_full()
                .h(px(29.))
                .px(px(8.))
                .rounded(px(7.))
                .justify_between()
                .text_color(if active_mark { t.text } else { t.text_secondary })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(icon(mark, 13., mark_color))
                        .child(label),
                )
                .when(active_mark, |s| s.child(icon(Icon::Check, 12., t.accent)))
                .when(!active_mark, |s| {
                    s.when_some(shortcut, |s, key| {
                        s.child(
                            div()
                                .text_size(px(10.))
                                .text_color(t.muted)
                                .child(key),
                        )
                    })
                })
        };

        items = items.child(
            menu_row(
                "pane-menu-split-right",
                Icon::SplitHorizontal,
                if is_herdr { teal } else { t.muted },
                if is_herdr {
                    "向右新建 Herdr 互通分屏"
                } else {
                    "向右分屏"
                },
                Some("Ctrl+\\"),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.workspace.pane_menu = None;
                let _ = this.workspace.layout.focus_pane(pane);
                this.split_terminal(SplitAxis::Horizontal, cx);
            })),
        );

        items = items.child(
            menu_row(
                "pane-menu-split-down",
                Icon::SplitVertical,
                if is_herdr { teal } else { t.muted },
                if is_herdr {
                    "向下新建 Herdr 互通分屏"
                } else {
                    "向下分屏"
                },
                Some("Ctrl+Shift+E"),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.workspace.pane_menu = None;
                let _ = this.workspace.layout.focus_pane(pane);
                this.split_terminal(SplitAxis::Vertical, cx);
            })),
        );

        if !is_herdr && has_herdr_bin {
            items = items.child(
                menu_row(
                    "pane-menu-split-herdr",
                    Icon::Link,
                    teal,
                    "向右新建 Herdr 编排分屏",
                    None,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.workspace.pane_menu = None;
                    let _ = this.workspace.layout.focus_pane(pane);
                    this.split_herdr_terminal(SplitAxis::Horizontal, cx);
                })),
            );
        }

        if multi_pane {
            items = items.child(
                menu_row(
                    "pane-menu-merge",
                    Icon::Merge,
                    t.muted,
                    "合并到相邻窗格",
                    None,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.workspace.pane_menu = None;
                    this.merge_pane_into_neighbor(pane, cx);
                })),
            );
            let is_max = self.workspace.maximized == Some(pane);
            items = items.child(
                menu_row(
                    "pane-menu-maximize",
                    if is_max { Icon::Minimize } else { Icon::Maximize },
                    t.muted,
                    if is_max {
                        "还原分屏布局"
                    } else {
                        "最大化此窗格"
                    },
                    None,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.workspace.pane_menu = None;
                    let _ = this.workspace.layout.focus_pane(pane);
                    this.workspace.maximized = if is_max { None } else { Some(pane) };
                    this.restore_terminal_focus(cx);
                    cx.notify();
                })),
            );
        }

        let mut tools_section = div()
            .pt(px(4.))
            .mt(px(4.))
            .border_t_1()
            .border_color(t.border_subtle);

        tools_section = tools_section
            .child(
                menu_row(
                    "pane-menu-find",
                    Icon::Search,
                    t.muted,
                    "查找终端输出",
                    Some("Ctrl+Shift+F"),
                    false,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.workspace.pane_menu = None;
                    let _ = this.workspace.layout.focus_pane(pane);
                    this.open_terminal_find(window, cx);
                })),
            )
            .child(
                menu_row(
                    "pane-menu-timeline",
                    Icon::Timeline,
                    if self.workspace.timeline_open {
                        t.accent
                    } else {
                        t.muted
                    },
                    "实时时间轴",
                    None,
                    self.workspace.timeline_open,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.workspace.pane_menu = None;
                    let _ = this.workspace.layout.focus_pane(pane);
                    this.workspace.timeline_open = !this.workspace.timeline_open;
                    cx.notify();
                })),
            )
            .child(
                menu_row(
                    "pane-menu-external",
                    Icon::ExternalLink,
                    t.muted,
                    "在外部终端打开",
                    None,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.workspace.pane_menu = None;
                    let _ = this.workspace.layout.focus_pane(pane);
                    if let Some(tab) = this.workspace.active() {
                        this.external_terminal(tab, cx);
                    }
                })),
            );

        if let Some(dir) = active_cwd {
            tools_section = tools_section.child(
                menu_row(
                    "pane-menu-explorer",
                    Icon::FolderSearch,
                    t.muted,
                    "打开当前目录",
                    None,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.workspace.pane_menu = None;
                    this.open_explorer(dir.clone(), cx);
                })),
            );
        }

        items = items.child(tools_section);
        Some(
            deferred(
                anchored()
                    .position(menu.position)
                    .snap_to_window()
                    .child(items),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    fn render_subagent_drawer(&self, t: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tab_id = self.workspace.subagent_drawer_tab?;
        let entry = self.workspace.tabs.get(&tab_id)?;
        let view = entry.view.read(cx);
        let tab_title = display_tab_title(&view.request.title, view.title.as_deref());
        let subagents: Vec<SubagentEntry> = view.agent.subagents.clone();
        let active_count = view.agent.active_subagents();
        let status_label = view.agent.status.label();
        let status_detail = view.agent.status_detail.clone();
        let purple: Hsla = rgb(0xa78bfa).into();

        Some(
            div()
                .id("subagent-drawer")
                .absolute()
                .bottom(px(34.))
                .left(px(12.))
                .w(px(320.))
                .max_h(px(280.))
                .rounded(px(11.))
                .bg(t.surface)
                .border_1()
                .border_color(t.border_strong)
                .shadow_lg()
                .overflow_hidden()
                .occlude()
                .flex()
                .flex_col()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.workspace.subagent_drawer_tab = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .px(px(12.))
                        .py(px(9.))
                        .bg(t.pane_header)
                        .border_b_1()
                        .border_color(t.border_subtle)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(icon(Icon::Bot, 14., purple))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.text)
                                        .child(format!("{tab_title} · 智能体运行态")),
                                ),
                        )
                        .child(
                            icon_button("close-subagent-drawer", Icon::X, "关闭", t)
                                .w(px(20.))
                                .h(px(20.))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.workspace.subagent_drawer_tab = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .id("subagent-drawer-list")
                        .min_h_0()
                        .flex_1()
                        .overflow_y_scroll()
                        .p(px(10.))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(t.muted)
                                .child(match status_detail {
                                    Some(detail) => format!("当前状态：{status_label} · {detail}"),
                                    None => format!("当前状态：{status_label}"),
                                }),
                        )
                        .when(subagents.is_empty(), |s| {
                            s.child(
                                div()
                                    .py(px(10.))
                                    .text_size(px(11.))
                                    .text_color(t.muted)
                                    .child(if active_count > 0 {
                                        format!("检测到 {active_count} 个子代理正在后台运行")
                                    } else {
                                        "当前暂无活跃子代理".into()
                                    }),
                            )
                        })
                        .children(subagents.into_iter().map(|sub| {
                            let color: Hsla = if sub.active { purple } else { t.green };
                            div()
                                .px(px(9.))
                                .py(px(7.))
                                .rounded(px(8.))
                                .bg(t.pane)
                                .border_1()
                                .border_color(if sub.active {
                                    purple.opacity(0.35)
                                } else {
                                    t.border_subtle
                                })
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(color))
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
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(t.text)
                                                .child(sub.label),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_size(px(10.))
                                                .text_color(t.muted)
                                                .child(sub.detail),
                                        ),
                                )
                                .child(
                                    div()
                                        .px(px(6.))
                                        .py(px(2.))
                                        .rounded_full()
                                        .bg(color.opacity(0.14))
                                        .text_size(px(9.5))
                                        .text_color(color)
                                        .child(if sub.active { "运行中" } else { "已完成" }),
                                )
                        })),
                )
                .into_any_element(),
        )
    }

    fn render_timeline_drawer(&self, t: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.workspace.timeline_open {
            return None;
        }
        let active_tab = self.workspace.active()?;
        let entry = self.workspace.tabs.get(&active_tab)?;
        let view = entry.view.read(cx);
        let tab_title = display_tab_title(&view.request.title, view.title.as_deref());
        let filter = self.workspace.timeline_filter;
        let all_events: Vec<TimelineEvent> = view.agent.timeline.clone();
        let total_count = all_events.len();
        let filtered: Vec<TimelineEvent> = all_events
            .into_iter()
            .filter(|ev| match filter {
                None => true,
                Some(kind) => ev.kind == kind,
            })
            .collect();

        let filter_pills: [(Option<TimelineKind>, &str); 4] = [
            (None, "全部"),
            (Some(TimelineKind::Prompt), "提问"),
            (Some(TimelineKind::Tool), "工具"),
            (Some(TimelineKind::Subagent), "子代理"),
        ];

        Some(
            div()
                .id("timeline-drawer")
                .w(px(268.))
                .h_full()
                .flex_shrink_0()
                .rounded(px(12.))
                .bg(t.surface)
                .border_1()
                .border_color(t.border)
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(42.))
                        .flex_shrink_0()
                        .px(px(12.))
                        .bg(t.pane_header)
                        .border_b_1()
                        .border_color(t.border_subtle)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .min_w_0()
                                .child(icon(Icon::Timeline, 13.5, t.accent))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.text)
                                        .child("实时时间轴"),
                                )
                                .child(
                                    div()
                                        .px(px(5.))
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(t.accent.opacity(0.14))
                                        .text_size(px(10.))
                                        .text_color(t.accent)
                                        .child(format!("{total_count}")),
                                ),
                        )
                        .child(
                            icon_button("close-timeline-drawer", Icon::X, "收起时间轴", t)
                                .w(px(22.))
                                .h(px(22.))
                                .rounded_full()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.workspace.timeline_open = false;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .px(px(10.))
                        .py(px(7.))
                        .border_b_1()
                        .border_color(t.border_subtle)
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .children(filter_pills.into_iter().enumerate().map(|(i, (kind, label))| {
                            let active = filter == kind;
                            div()
                                .id(("timeline-filter", i))
                                .cursor_pointer()
                                .px(px(7.))
                                .py(px(3.))
                                .rounded_full()
                                .text_size(px(10.5))
                                .font_weight(if active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .bg(if active {
                                    t.accent.opacity(0.16)
                                } else {
                                    gpui::transparent_black()
                                })
                                .text_color(if active { t.accent } else { t.muted })
                                .hover(|s| s.bg(t.surface_hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.workspace.timeline_filter = kind;
                                    cx.notify();
                                }))
                                .child(label)
                        })),
                )
                .child(
                    div()
                        .id("timeline-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(px(10.))
                        .py(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .when(filtered.is_empty(), |s| {
                            s.child(
                                div()
                                    .py(px(24.))
                                    .px(px(10.))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(icon(Icon::Timeline, 22., t.muted.opacity(0.5)))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(t.muted)
                                            .text_center()
                                            .child(format!("{tab_title} 暂无时间轴事件")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .text_color(t.muted.opacity(0.75))
                                            .text_center()
                                            .child("纯内存记录当前会话的提问、工具与子代理节点，点击可跳转定位"),
                                    ),
                            )
                        })
                        .children(filtered.into_iter().rev().map(|ev| {
                            let dot_color: Hsla = rgb(ev.kind.color_hex()).into();
                            let line_target = ev.line;
                            let needle = if !ev.detail.trim().is_empty() {
                                Some(ev.detail.clone())
                            } else {
                                Some(ev.title.clone())
                            };
                            let id = ev.seq as usize;
                            div()
                                .id(("timeline-ev", id))
                                .px(px(8.))
                                .py(px(6.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(gpui::transparent_black())
                                .when(line_target.is_some(), |s| {
                                    s.cursor_pointer()
                                        .hover(|h| {
                                            h.bg(t.surface_hover)
                                                .border_color(t.border_subtle)
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let (Some(line), Some(entry)) =
                                                (line_target, this.workspace.tabs.get(&active_tab))
                                            {
                                                let outcome = entry.view.update(cx, |v, cx| {
                                                    v.jump_to_timeline(line, needle.as_deref(), cx)
                                                });
                                                if let Some(res) = outcome {
                                                    if res.alternate_screen {
                                                        this.message(
                                                            Ok("当前终端处于全屏 TUI 模式，不支持历史回滚定位".into()),
                                                            cx,
                                                        );
                                                    }
                                                }
                                            }
                                        }))
                                })
                                .flex()
                                .items_start()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .mt(px(4.))
                                        .w(px(7.))
                                        .h(px(7.))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .bg(dot_color),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(6.))
                                                .child(
                                                    div()
                                                        .text_size(px(10.))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(dot_color)
                                                        .child(ev.kind.label()),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(9.5))
                                                        .text_color(t.muted)
                                                        .child(ev.time_label),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_size(px(11.5))
                                                .text_color(t.text)
                                                .child(ev.title),
                                        )
                                        .when(!ev.detail.is_empty(), |s| {
                                            s.child(
                                                div()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_size(px(10.))
                                                    .text_color(t.muted)
                                                    .child(ev.detail),
                                            )
                                        }),
                                )
                        })),
                )
                .into_any_element(),
        )
    }

    pub fn render_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let vp = window.viewport_size();
        self.workspace.viewport_size = (f32::from(vp.width), f32::from(vp.height));
        if std::mem::take(&mut self.workspace.find_pending) && self.modal.is_none() {
            self.open_terminal_find(window, cx);
        }
        if std::mem::take(&mut self.workspace.focus_pending) && self.modal.is_none() {
            if let Some(entry) = self
                .workspace
                .active()
                .and_then(|id| self.workspace.tabs.get(&id))
            {
                window.focus(&entry.view.read(cx).focus);
            } else {
                window.focus(&self.focus);
            }
        }
        let t = self.t();
        let settings = self.active_settings().clone();
        let wallpaper = self.resolve_wallpaper_path(&settings);
        let fill_workspace_wallpaper = settings.bg_fill_workspace
            .then_some(wallpaper.clone())
            .flatten();
        let bg_is_contain = settings.bg_fit == "contain";
        let bg_opacity = settings.bg_opacity.clamp(0.05, 1.0);
        let bg_darken = settings.bg_darken.clamp(0.0, 0.95);

        let root = self.workspace.layout.root().clone();
        let pane = self
            .workspace
            .maximized
            .and_then(|pane| find_pane(&root, pane))
            .unwrap_or(&root);
        let content = if self.workspace.tabs.is_empty() {
            div()
                .relative()
                .size_full()
                .min_w_0()
                .rounded(px(12.))
                .overflow_hidden()
                .bg(if wallpaper.is_some() {
                    t.pane.opacity(0.84)
                } else {
                    t.pane
                })
                .border_1()
                .border_color(t.border)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(14.))
                .p(px(24.))
                .when_some(
                    (!settings.bg_fill_workspace).then_some(wallpaper.clone()).flatten(),
                    |s, path| {
                        s.child(
                            img(path)
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(if bg_is_contain {
                                    ObjectFit::Contain
                                } else {
                                    ObjectFit::Cover
                                })
                                .opacity(bg_opacity),
                        )
                        .child(div().absolute().inset_0().bg(t.pane.opacity(bg_darken)))
                    },
                )
                .when(self.sidebar_hidden, |s| {
                    s.child(
                        div().absolute().top(px(12.)).left(px(12.)).child(
                            icon_button(
                                "empty-show-sidebar",
                                Icon::PanelLeftOpen,
                                "展开侧边栏 (Ctrl+B)",
                                t,
                            )
                            .rounded_full()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sidebar_hidden = false;
                                cx.notify();
                            })),
                        ),
                    )
                })
                .child(
                    div()
                        .relative()
                        .w(px(72.))
                        .h(px(72.))
                        .rounded(px(20.))
                        .bg(t.accent.opacity(if t.is_dark { 0.08 } else { 0.06 }))
                        .border_1()
                        .border_color(t.accent.opacity(0.22))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(clideck_logo(52.)),
                )
                .child(
                    div()
                        .relative()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text)
                        .child("无活跃终端"),
                )
                .child(
                    div()
                        .relative()
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .text_center()
                        .child("Ctrl+Shift+T 新建终端，或从左侧项目列表双击启动"),
                )
                .child(
                    button("empty-terminal", "打开终端", ButtonStyle::Primary, t)
                        .relative()
                        .mt(px(4.))
                        .h(px(34.))
                        .px(px(22.))
                        .rounded_full()
                        .font_weight(FontWeight::MEDIUM)
                        .on_click(cx.listener(|this, _, _, cx| this.new_terminal(cx))),
                )
                .into_any_element()
        } else {
            let timeline_w = if self.workspace.timeline_open {
                276.
            } else {
                0.
            };
            let width = f32::from(window.viewport_size().width)
                - 16.
                - timeline_w
                - if self.sidebar_hidden {
                    0.
                } else {
                    self.active_sidebar_width() + 4.
                };
            self.render_pane(pane, width, cx)
        };

        // Gather practical live telemetry for the smart bottom status bar.
        let active_tab_id = self.workspace.active();
        let active_info = active_tab_id
            .and_then(|id| self.workspace.tabs.get(&id))
            .map(|entry| {
                let view = entry.view.read(cx);
                (
                    view.request.spec.cwd.clone(),
                    view.grid_dimensions(),
                    view.font_size,
                )
            });
        let active_cwd = active_info.as_ref().and_then(|(cwd, _, _)| cwd.clone());
        let active_branch = active_cwd
            .as_deref()
            .and_then(|cwd| self.cached_git_branch(cwd));
        let active_herdr_addr = active_tab_id
            .and_then(|id| self.workspace.tabs.get(&id))
            .and_then(|entry| entry.view.read(cx).request.herdr_address.clone());
        let mut visible_pane_tabs = Vec::new();
        collect_visible_pane_tabs(self.workspace.layout.root(), &mut visible_pane_tabs);
        let mut visible_herdr_addrs = Vec::new();
        let mut visible_local_panes = 0usize;
        for (_, tab_opt) in &visible_pane_tabs {
            if let Some(tab_id) = tab_opt {
                if let Some(entry) = self.workspace.tabs.get(tab_id) {
                    if let Some(addr) = &entry.view.read(cx).request.herdr_address {
                        if !visible_herdr_addrs.contains(addr) {
                            visible_herdr_addrs.push(addr.clone());
                        }
                    } else {
                        visible_local_panes += 1;
                    }
                }
            }
        }
        let herdr_status_pill: Option<(String, bool, String)> =
            if visible_herdr_addrs.len() >= 2 {
                let summary = if visible_herdr_addrs.len() == 2 {
                    format!(
                        "Herdr 互通 · {} ↔ {}",
                        visible_herdr_addrs[0], visible_herdr_addrs[1]
                    )
                } else {
                    format!(
                        "Herdr 互通 · {} ↔ {} (+{})",
                        visible_herdr_addrs[0],
                        visible_herdr_addrs[1],
                        visible_herdr_addrs.len() - 2
                    )
                };
                let copy = visible_herdr_addrs.join(" ");
                Some((summary, true, copy))
            } else if let Some(addr) = active_herdr_addr {
                if visible_pane_tabs.len() > 1 && visible_local_panes > 0 {
                    Some((format!("Herdr {addr} · 另侧为本地终端"), false, addr))
                } else {
                    Some((format!("Herdr {addr}"), true, addr))
                }
            } else {
                None
            };

        let mut running_agents = 0usize;
        let mut attention_tab: Option<TabId> = None;
        let mut attention_count = 0usize;
        let mut total_subagents = 0usize;
        let mut subagent_tab: Option<TabId> = None;
        for (&tab_id, entry) in &self.workspace.tabs {
            let view = entry.view.read(cx);
            if !view.running() {
                continue;
            }
            match view.agent.status {
                AgentStatus::Running => running_agents += 1,
                AgentStatus::Attention => {
                    attention_count += 1;
                    attention_tab.get_or_insert(tab_id);
                }
                _ => {}
            }
            let subs = view.agent.active_subagents();
            if subs > 0 {
                total_subagents += subs;
                subagent_tab.get_or_insert(tab_id);
            }
        }

        let purple: Hsla = rgb(0xa78bfa).into();
        let amber: Hsla = rgb(0xff9e64).into();
        let teal: Hsla = rgb(0x14b8a6).into();
        let tab_menu = self.render_tab_context_menu(t, cx);
        let pane_menu = self.render_pane_menu(t, cx);
        let subagent_drawer = self.render_subagent_drawer(t, cx);
        let timeline_drawer = self.render_timeline_drawer(t, cx);

        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(t.stage)
            .when_some(fill_workspace_wallpaper, |s, path| {
                s.child(
                    img(path)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(if bg_is_contain {
                            ObjectFit::Contain
                        } else {
                            ObjectFit::Cover
                        })
                        .opacity(bg_opacity),
                )
                .child(div().absolute().inset_0().bg(t.stage.opacity(bg_darken)))
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .px(px(8.))
                    .pt(px(4.))
                    .pb(px(5.))
                    .flex()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().h_full().child(content))
                    .when_some(timeline_drawer, |s, drawer| s.child(drawer)),
            )
            // Smart, genuinely useful interactive status bar (zero static shortcut spam!)
            .child(
                div()
                    .relative()
                    .h(px(26.))
                    .flex_shrink_0()
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .bg(if settings.bg_fill_workspace && wallpaper.is_some() {
                        t.stage.opacity(0.82)
                    } else {
                        t.stage
                    })
                    .text_size(px(10.5))
                    .text_color(t.muted)
                    // Left: live CWD (click to open Explorer) + Git branch + AI Agent/Subagent badges
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .when_some(active_cwd.clone(), |s, cwd| {
                                let display = shorten_display_path(&cwd);
                                let copy_cwd = cwd.clone();
                                s.child(
                                    div()
                                        .id("status-cwd")
                                        .max_w(px(300.))
                                        .h(px(20.))
                                        .px(px(6.))
                                        .rounded(px(5.))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .cursor_pointer()
                                        .hover(|h| h.bg(t.surface_hover).text_color(t.text))
                                        .child(icon(Icon::Folder, 11., t.muted))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .child(display),
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.open_explorer(cwd.clone(), cx);
                                        }))
                                        .on_mouse_down(
                                            MouseButton::Right,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.write_to_clipboard(
                                                    gpui::ClipboardItem::new_string(
                                                        copy_cwd.to_string_lossy().to_string(),
                                                    ),
                                                );
                                                this.message(Ok("已复制当前路径".into()), cx);
                                                cx.stop_propagation();
                                            }),
                                        ),
                                )
                            })
                            .when_some(active_branch, |s, branch| {
                                s.child(
                                    div()
                                        .h(px(18.))
                                        .px(px(6.))
                                        .rounded_full()
                                        .bg(t.green_soft)
                                        .flex()
                                        .items_center()
                                        .gap(px(3.))
                                        .text_size(px(10.))
                                        .text_color(t.green)
                                        .child(icon(Icon::GitBranch, 9.5, t.green))
                                        .child(branch),
                                )
                            })
                            .when_some(herdr_status_pill, |s, (label, linked, copy_text)| {
                                let pill_color = if linked { teal } else { amber };
                                s.child(
                                    div()
                                        .id("status-herdr-link")
                                        .h(px(18.))
                                        .px(px(6.))
                                        .rounded_full()
                                        .bg(pill_color.opacity(0.16))
                                        .border_1()
                                        .border_color(pill_color.opacity(0.38))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .cursor_pointer()
                                        .text_size(px(10.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(pill_color)
                                        .hover(move |h| h.bg(pill_color.opacity(0.24)))
                                        .child(icon(Icon::Link, 9.5, pill_color))
                                        .child(label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                                copy_text.clone(),
                                            ));
                                            this.message(
                                                Ok(format!("已复制 Herdr 会话地址：{copy_text}")),
                                                cx,
                                            );
                                        })),
                                )
                            })
                            .when(active_cwd.is_none(), |s| {
                                s.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .w(px(5.5))
                                                .h(px(5.5))
                                                .rounded_full()
                                                .bg(t.muted),
                                        )
                                        .child(format!("{} 个项目就绪", self.state.projects.len())),
                                )
                            })
                            .when(running_agents > 0, |s| {
                                s.child(
                                    div()
                                        .h(px(18.))
                                        .px(px(6.))
                                        .rounded_full()
                                        .bg(purple.opacity(0.15))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .text_size(px(10.))
                                        .text_color(purple)
                                        .child(div().w(px(5.)).h(px(5.)).rounded_full().bg(purple))
                                        .child(format!("{running_agents} 智能体运行中")),
                                )
                            })
                            .when(total_subagents > 0, |s| {
                                let target = subagent_tab.or(active_tab_id);
                                s.child(
                                    div()
                                        .id("status-subagents")
                                        .h(px(18.))
                                        .px(px(6.))
                                        .rounded_full()
                                        .bg(purple.opacity(0.18))
                                        .border_1()
                                        .border_color(purple.opacity(0.4))
                                        .flex()
                                        .items_center()
                                        .gap(px(3.))
                                        .cursor_pointer()
                                        .text_size(px(10.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(purple)
                                        .child(icon(Icon::Zap, 9.5, purple))
                                        .child(format!("{total_subagents} 个子代理"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(tab) = target {
                                                this.workspace.subagent_drawer_tab =
                                                    if this.workspace.subagent_drawer_tab == Some(tab)
                                                    {
                                                        None
                                                    } else {
                                                        Some(tab)
                                                    };
                                                cx.notify();
                                            }
                                        })),
                                )
                            })
                            .when(attention_count > 0, |s| {
                                s.child(
                                    div()
                                        .id("status-attention")
                                        .h(px(18.))
                                        .px(px(6.))
                                        .rounded_full()
                                        .bg(amber.opacity(0.18))
                                        .border_1()
                                        .border_color(amber.opacity(0.45))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .cursor_pointer()
                                        .text_size(px(10.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(amber)
                                        .child(div().w(px(5.)).h(px(5.)).rounded_full().bg(amber))
                                        .child(format!("{attention_count} 待确认"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if let Some(tab) = attention_tab {
                                                this.activate_terminal(tab, window, cx);
                                            }
                                        })),
                                )
                            }),
                    )
                    // Right: live update badge + terminal cols×rows + zoom badge + clickable theme pill
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .when_some(
                                match &self.update_state {
                                    crate::updater::UpdateState::Available(info) => {
                                        Some((format!("发现新版本 v{}", info.version), false))
                                    }
                                    crate::updater::UpdateState::Downloading { info, progress } => {
                                        let label = match progress.percent() {
                                            Some(p) => format!("下载 v{} · {p}%", info.version),
                                            None => format!("正在下载 v{}…", info.version),
                                        };
                                        Some((label, true))
                                    }
                                    crate::updater::UpdateState::ReadyToInstall { info, .. } => {
                                        Some((format!("v{} 已就绪 · 点击安装", info.version), false))
                                    }
                                    _ => None,
                                },
                                |s, (label, _)| {
                                    s.child(
                                        div()
                                            .id("status-update-pill")
                                            .h(px(18.))
                                            .px(px(7.))
                                            .rounded_full()
                                            .bg(t.accent.opacity(0.18))
                                            .border_1()
                                            .border_color(t.accent.opacity(0.45))
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .cursor_pointer()
                                            .text_size(px(10.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.accent)
                                            .hover(|h| h.bg(t.accent.opacity(0.28)))
                                            .child(div().w(px(5.)).h(px(5.)).rounded_full().bg(t.accent))
                                            .child(label)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.modal = Some(crate::modals::Modal::Update);
                                                cx.notify();
                                            })),
                                    )
                                },
                            )
                            .when_some(active_info, |s, (_, (cols, rows), font_size)| {
                                s.child(
                                    div()
                                        .text_size(px(10.))
                                        .text_color(t.muted)
                                        .child(format!("{cols}×{rows}")),
                                )
                                .child(
                                    div()
                                        .id("status-zoom")
                                        .h(px(18.))
                                        .px(px(5.))
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .hover(|h| h.bg(t.surface_hover).text_color(t.text))
                                        .text_size(px(10.))
                                        .text_color(if self.workspace.zoom.abs() > 0.05 {
                                            t.accent
                                        } else {
                                            t.muted
                                        })
                                        .child(format!("{font_size:.1}px"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.zoom_terminal(None, cx);
                                        })),
                                )
                            })
                            .when(wallpaper.is_some(), |s| {
                                s.child(
                                    div()
                                        .id("status-wallpaper")
                                        .h(px(18.))
                                        .px(px(5.))
                                        .rounded(px(4.))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .hover(|h| h.bg(t.surface_hover))
                                        .child(icon(Icon::Image, 11., t.accent))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_settings_at(
                                                crate::modals::SettingsTab::Appearance,
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .id("status-theme-pill")
                                    .h(px(18.))
                                    .px(px(6.))
                                    .rounded(px(4.))
                                    .bg(t.accent_soft)
                                    .text_size(px(10.))
                                    .text_color(t.accent)
                                    .cursor_pointer()
                                    .hover(|h| h.bg(t.accent.opacity(0.22)))
                                    .child(t.label())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_settings_at(
                                            crate::modals::SettingsTab::Appearance,
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            )
            // Auto-dismissing floating toast (never occupies permanent bottom-bar space!)
            .when_some(self.notice.clone(), |s, (message, error)| {
                let badge_color = if error { t.danger } else { t.green };
                s.child(
                    div()
                        .id("floating-toast")
                        .absolute()
                        .bottom(px(34.))
                        .right(px(14.))
                        .max_w(px(360.))
                        .px(px(12.))
                        .py(px(7.))
                        .rounded_full()
                        .bg(t.surface)
                        .border_1()
                        .border_color(badge_color.opacity(0.45))
                        .shadow_lg()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .occlude()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.notice = None;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .w(px(7.))
                                .h(px(7.))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(badge_color),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text)
                                .child(message),
                        )
                        .child(icon(Icon::X, 11., t.muted)),
                )
            })
            // Floating In-Terminal Search Bar (Ctrl+Shift+F)
            .when(self.workspace.find_open, |s| {
                let Some(input) = self.workspace.find_input.clone() else {
                    return s;
                };
                let (cur, total) = self
                    .workspace
                    .active()
                    .and_then(|id| self.workspace.tabs.get(&id))
                    .map(|e| {
                        let v = e.view.read(cx);
                        let n = v.search_matches.len();
                        (if n == 0 { 0 } else { v.search_index + 1 }, n)
                    })
                    .unwrap_or((0, 0));
                let has_query = !input.read(cx).value().trim().is_empty();
                s.child(
                    div()
                        .id("terminal-find-bar")
                        .absolute()
                        .top(px(54.))
                        .right(px(20.))
                        .w(px(310.))
                        .h(px(36.))
                        .px(px(8.))
                        .rounded(px(10.))
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.border_strong)
                        .shadow_lg()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .occlude()
                        .child(icon(Icon::Search, 13., t.accent))
                        .child(div().flex_1().min_w_0().child(input))
                        .when(has_query, |s| {
                            s.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(10.5))
                                    .text_color(if total == 0 { t.danger } else { t.muted })
                                    .child(format!("{cur}/{total}")),
                            )
                        })
                        .child(
                            icon_button("find-prev", Icon::ArrowUp, "上一处", t)
                                .w(px(22.))
                                .h(px(22.))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.step_terminal_find(-1, cx);
                                })),
                        )
                        .child(
                            icon_button("find-next", Icon::ArrowDown, "下一处", t)
                                .w(px(22.))
                                .h(px(22.))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.step_terminal_find(1, cx);
                                })),
                        )
                        .child(
                            icon_button("find-close", Icon::X, "关闭查找 (Esc)", t)
                                .w(px(22.))
                                .h(px(22.))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_terminal_find(window, cx);
                                })),
                        ),
                )
            })
            .when_some(subagent_drawer, |s, drawer| s.child(drawer))
            .when_some(tab_menu, |s, menu| s.child(menu))
            .when_some(pane_menu, |s, menu| s.child(menu))
            .into_any_element()
    }
}

fn shorten_display_path(path: &Path) -> String {
    let text = path.to_string_lossy().to_string();
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let home_str = PathBuf::from(home).to_string_lossy().to_string();
        if !home_str.is_empty() && text.starts_with(&home_str) {
            return format!("~{}", &text[home_str.len()..]);
        }
    }
    text
}

fn display_tab_title(request_title: &str, osc_title: Option<&str>) -> String {
    let Some(raw) = osc_title.map(str::trim).filter(|s| !s.is_empty()) else {
        return request_title.to_string();
    };
    let lower = raw.to_ascii_lowercase();
    let is_exec_path = (lower.contains('\\') || lower.contains('/'))
        && (lower.ends_with(".exe")
            || lower.ends_with(".cmd")
            || lower.ends_with(".bat")
            || lower.ends_with("herdr-core"));
    let is_default_shell_title = is_exec_path
        || matches!(
            lower.as_str(),
            "windows powershell" | "powershell" | "powershell 7" | "command prompt" | "cmd"
        )
        || matches!(
            lower.as_str(),
            "powershell.exe" | "pwsh.exe" | "cmd.exe" | "wsl.exe" | "bash.exe" | "herdr-core.exe"
        );
    if is_default_shell_title && !request_title.trim().is_empty() {
        request_title.to_string()
    } else {
        raw.to_string()
    }
}

fn collect_visible_pane_tabs(node: &PaneNode, out: &mut Vec<(PaneId, Option<TabId>)>) {
    match node {
        PaneNode::Leaf {
            pane_id,
            active_tab,
            ..
        } => out.push((*pane_id, *active_tab)),
        PaneNode::Split { first, second, .. } => {
            collect_visible_pane_tabs(first, out);
            collect_visible_pane_tabs(second, out);
        }
    }
}

fn find_pane(node: &PaneNode, pane: PaneId) -> Option<&PaneNode> {
    match node {
        PaneNode::Leaf { pane_id, .. } => (*pane_id == pane).then_some(node),
        PaneNode::Split { first, second, .. } => {
            find_pane(first, pane).or_else(|| find_pane(second, pane))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{TabDropZone, display_tab_title, resolve_drop_zone};
    use gpui::{Bounds, point, px, size};

    #[test]
    fn keeps_project_title_when_shell_sets_executable_path_as_osc_title() {
        assert_eq!(
            display_tab_title(
                "Codex CLI",
                Some(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"),
            ),
            "Codex CLI"
        );
        assert_eq!(
            display_tab_title("Codex CLI", Some("Windows PowerShell")),
            "Codex CLI"
        );
        assert_eq!(
            display_tab_title(
                "antigravity · cli-managerv2",
                Some(r"C:\Users\80470\AppData\Local\Programs\herdr-core\herdr-core.exe"),
            ),
            "antigravity · cli-managerv2"
        );
        assert_eq!(
            display_tab_title("Codex CLI", Some("claude · cli-managerv2")),
            "claude · cli-managerv2"
        );
    }

    #[test]
    fn drop_zone_resolves_edges_for_same_pane_and_center_for_cross_pane() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(1000.), px(600.)));
        assert_eq!(
            resolve_drop_zone(point(px(120.), px(300.)), bounds, true),
            TabDropZone::Left
        );
        assert_eq!(
            resolve_drop_zone(point(px(880.), px(300.)), bounds, true),
            TabDropZone::Right
        );
        assert_eq!(
            resolve_drop_zone(point(px(500.), px(60.)), bounds, true),
            TabDropZone::Top
        );
        assert_eq!(
            resolve_drop_zone(point(px(500.), px(540.)), bounds, true),
            TabDropZone::Bottom
        );
        assert_eq!(
            resolve_drop_zone(point(px(500.), px(300.)), bounds, false),
            TabDropZone::Center
        );
    }
}
