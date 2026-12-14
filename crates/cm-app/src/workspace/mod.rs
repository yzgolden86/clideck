//! Native terminal workspace: recursive split layout, drag-to-split tabs,
//! custom GPU wallpaper layer, AI agent/subagent monitor, and independent tab entities.
pub(crate) mod agent_monitor;
mod grid;
mod terminal_view;

use crate::ui::{
    AppView,
    components::{ButtonStyle, button, icon_button, text_input::TextInput},
    icons::{Icon, cli_icon_for, clideck_logo, icon},
    theme::{Theme, resolve_terminal_colors},
};
use agent_monitor::{
    AgentHookServer, AgentStatus, SubagentEntry, TimelineEvent, TimelineKind, parse_hook_tab_id,
};
use cm_core::git_head::read_git_branch;
use cm_pty::{
    external::{ExternalTab, launch_external_console, launch_windows_terminal},
    shell::{PtySpawnSpec, build_shell_launch},
};
use cm_terminal::{DropEdge, LayoutManager, PaneId, PaneNode, SplitAxis, SplitId, TabId};
use gpui::{
    AnyElement, App, Bounds, Context, CursorStyle, Entity, EventEmitter, FontWeight, Hsla,
    KeyBinding, MouseButton, ObjectFit, Pixels, Point, Subscription, Window, actions, anchored,
    canvas, deferred, div, img, prelude::*, px, relative, rgb,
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
    pub spec: PtySpawnSpec,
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
        KeyBinding::new("ctrl-w", CloseTerminal, None),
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
    mark: Icon,
    accent: Hsla,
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
            .child(icon(self.mark, 13., self.accent))
            .child(self.title.clone())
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

    pub fn open_embedded(&mut self, mut request: OpenEmbeddedTerminal, cx: &mut Context<Self>) {
        let tab = TabId(self.workspace.id());
        if let Some(server) = &self.workspace.hook_server {
            server.inject_env(tab, &mut request.spec.env);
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
            TerminalEvent::Command(command) => match *command {
                "close" => this.close_terminal(tab, cx),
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

    fn default_request(&self) -> Result<OpenEmbeddedTerminal, String> {
        let shell = if self.state.settings.default_shell.is_empty() {
            "powershell"
        } else {
            &self.state.settings.default_shell
        };
        let spec = build_shell_launch(
            shell,
            Some(&self.state.paths.data_dir),
            None,
            &HashMap::new(),
        )?;
        Ok(OpenEmbeddedTerminal {
            project_id: String::new(),
            title: "Shell".into(),
            spec,
        })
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
        let tab = ExternalTab {
            title: request.title,
            cwd: request.spec.cwd,
            shell: request.spec.exe,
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
            self.sync_active_tab_flags(cx);
            self.restore_terminal_focus(cx);
            cx.notify();
        }
    }

    fn split_terminal(&mut self, axis: SplitAxis, cx: &mut Context<Self>) {
        if self.workspace.tabs.is_empty() {
            self.new_terminal(cx);
        }
        let split = SplitId(self.workspace.id());
        let pane = PaneId(self.workspace.id());
        let active_request = self
            .workspace
            .active()
            .and_then(|id| self.workspace.tabs.get(&id))
            .map(|entry| entry.view.read(cx).request.clone());
        let request = match active_request {
            Some(active) => build_shell_launch(
                &active.spec.exe,
                active.spec.cwd.as_deref(),
                None,
                &active.spec.env,
            )
            .map(|spec| OpenEmbeddedTerminal {
                project_id: active.project_id,
                title: active.title,
                spec,
            }),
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
                    let preset = self
                        .state
                        .project(&view.request.project_id)
                        .and_then(|p| cm_core::presets::find_preset(&p.cli_tool));
                    let accent = preset
                        .map(|p| crate::ui::theme::color(p.accent_hex, t.accent))
                        .unwrap_or(t.accent);
                    let mark = self
                        .state
                        .project(&view.request.project_id)
                        .map(|p| cli_icon_for(&p.cli_tool))
                        .unwrap_or(Icon::CliShell);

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
                        mark,
                        accent,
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
                            .child(icon(mark, 13.5, accent))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(px(11.5))
                                    .child(title),
                            )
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
                                icon_button(format!("close-tab-{}", tab.0), Icon::X, "关闭终端", t)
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

                let mut tools = div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .flex_shrink_0()
                    .child(
                        icon_button(
                            format!("pane-{}-new", pane.0),
                            Icon::Plus,
                            "新建终端标签 (Ctrl+Shift+T)",
                            t,
                        )
                        .rounded(px(7.))
                        .when(compact, |s| s.w(px(22.)).h(px(22.)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this.workspace.layout.focus_pane(pane);
                            this.new_terminal(cx);
                        })),
                    )
                    .child(
                        div()
                            .w(px(1.))
                            .h(px(14.))
                            .mx(px(3.))
                            .bg(t.border_subtle),
                    );
                if multi_pane {
                    tools = tools.child(
                        icon_button(
                            format!("pane-{}-merge", pane.0),
                            Icon::Merge,
                            "合并此窗格到相邻 Pane",
                            t,
                        )
                        .rounded(px(7.))
                        .when(compact, |s| s.w(px(22.)).h(px(22.)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.merge_pane_into_neighbor(pane, cx);
                        })),
                    );
                }
                for (command, mark, tip) in [
                    ("find", Icon::Search, "查找终端输出 (Ctrl+Shift+F)"),
                    ("timeline", Icon::Timeline, "实时时间轴"),
                    ("right", Icon::SplitHorizontal, "左右分屏（或拖拽标签到边缘）"),
                    ("down", Icon::SplitVertical, "上下分屏（或拖拽标签到边缘）"),
                    ("external", Icon::ExternalLink, "在外部终端打开"),
                    (
                        "maximize",
                        if self.workspace.maximized == Some(pane) {
                            Icon::Minimize
                        } else {
                            Icon::Maximize
                        },
                        "最大化或还原 Pane",
                    ),
                ] {
                    let is_timeline_active = command == "timeline" && self.workspace.timeline_open;
                    tools = tools.child(
                        icon_button(format!("pane-{}-{command}", pane.0), mark, tip, t)
                            .rounded(px(7.))
                            .when(compact, |s| s.w(px(22.)).h(px(22.)))
                            .when(is_timeline_active, |s| {
                                s.bg(t.accent.opacity(0.16))
                                    .border_1()
                                    .border_color(t.accent.opacity(0.35))
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let _ = this.workspace.layout.focus_pane(pane);
                                match command {
                                    "find" => this.open_terminal_find(window, cx),
                                    "timeline" => {
                                        this.workspace.timeline_open = !this.workspace.timeline_open;
                                        cx.notify();
                                    }
                                    "right" => this.split_terminal(SplitAxis::Horizontal, cx),
                                    "down" => this.split_terminal(SplitAxis::Vertical, cx),
                                    "external" => {
                                        if let Some(tab) = this.workspace.active() {
                                            this.external_terminal(tab, cx);
                                        }
                                    }
                                    _ => {
                                        this.workspace.maximized =
                                            if this.workspace.maximized == Some(pane) {
                                                None
                                            } else {
                                                Some(pane)
                                            };
                                        this.restore_terminal_focus(cx);
                                        cx.notify();
                                    }
                                }
                            })),
                    );
                }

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
        for (id, label, mark) in [
            ("tab-find", "查找输出 (Ctrl+Shift+F)", Icon::Search),
            ("tab-copy-cwd", "复制工作目录", Icon::Copy),
            ("tab-external", "在外部终端打开", Icon::ExternalLink),
            ("tab-restart", "重新启动终端", Icon::RotateCw),
            ("tab-close", "关闭终端", Icon::X),
        ] {
            let danger = id == "tab-close";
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
                                                entry.view.update(cx, |v, cx| {
                                                    v.scroll_to_line(line, cx);
                                                });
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
        let tab_menu = self.render_tab_context_menu(t, cx);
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
                                    crate::updater::UpdateState::Downloading(info) => {
                                        Some((format!("正在下载 v{}…", info.version), true))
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
    let is_default_shell_title = matches!(
        lower.as_str(),
        "windows powershell" | "powershell" | "powershell 7" | "command prompt" | "cmd"
    ) || lower.ends_with("\\powershell.exe")
        || lower.ends_with("\\pwsh.exe")
        || lower.ends_with("\\cmd.exe")
        || lower.ends_with("\\wsl.exe")
        || lower.ends_with("\\bash.exe")
        || matches!(
            lower.as_str(),
            "powershell.exe" | "pwsh.exe" | "cmd.exe" | "wsl.exe" | "bash.exe"
        );
    if is_default_shell_title && !request_title.trim().is_empty() {
        request_title.to_string()
    } else {
        raw.to_string()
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
