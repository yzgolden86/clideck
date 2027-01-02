//! Native terminal workspace: recursive split layout, drag-to-split tabs,
//! custom GPU wallpaper layer, AI agent/subagent monitor, and independent tab entities.
pub(crate) mod agent_monitor;
pub(crate) mod clipboard_media;
pub(crate) mod file_explorer;
mod grid;
pub(crate) mod herdr_bridge;
pub(crate) mod history_timeline;
pub(crate) mod markdown_preview;
pub(crate) mod process_memory;
mod terminal_view;

use crate::ui::{
    AppView,
    components::{ButtonStyle, button, icon_button, text_input::TextInput},
    icons::{
        Icon, cli_brand_logo, cli_brand_stack, cli_icon_for, clideck_logo, dedupe_brand_tools,
        default_folder_color, icon, tinted_icon,
    },
    theme::{Theme, resolve_terminal_colors},
};
use agent_monitor::{
    AgentHookServer, AgentStatus, SubagentEntry, TimelineEvent, TimelineKind,
    flash_taskbar_if_background, parse_hook_tab_id,
};
use cm_core::git_head::read_git_branch;
use cm_core::{
    model::Project,
    workspace_session::{
        SavedPaneNode, SavedSplitAxis, SavedTab, SavedWorkspaceTab, WorkspaceSessionSnapshot,
    },
};
use cm_pty::{
    external::{ExternalTab, launch_external_console, launch_windows_terminal},
    shell::{PtySpawnSpec, ShellHistoryMode, apply_shell_history_isolation, build_shell_launch},
};
use cm_terminal::{DropEdge, LayoutManager, PaneId, PaneNode, SplitAxis, SplitId, TabId};
use file_explorer::{ExplorerFileKind, FileExplorerState, format_file_size};
use gpui::{
    AnyElement, App, Bounds, BoxShadow, Context, CursorStyle, Entity, EventEmitter, FontWeight,
    Hsla, KeyBinding, MouseButton, ObjectFit, Pixels, Point, Subscription, Window, actions,
    anchored, canvas, deferred, div, hsla, img, linear_color_stop, linear_gradient, point,
    prelude::*, px, relative, rgb,
};
use herdr_bridge::{HerdrGroupMode, HerdrServerInfo, HerdrTerminalInfo, HerdrUpdateState};
use history_timeline::{HistoricalTimelineResult, load_recent_history};
use process_memory::{current_process_memory_bytes, format_memory_label};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};
use terminal_view::{TerminalEvent, TerminalView};

#[derive(Clone, Debug)]
pub(crate) struct OpenEmbeddedTerminal {
    pub project_id: String,
    pub title: String,
    pub cli_tool: String,
    pub spec: PtySpawnSpec,
    pub herdr_address: Option<String>,
    pub shell_only: bool,
    pub startup_cmd: Option<String>,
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
        ToggleBroadcastInput,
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
        KeyBinding::new("ctrl-shift-i", ToggleBroadcastInput, None),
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

fn resolve_effective_cli_tool(
    session_cli_tool: &str,
    project_cli_tool: Option<&str>,
    herdr_address: Option<&str>,
    shell_only: bool,
) -> String {
    let session = session_cli_tool.trim();
    if !session.is_empty() {
        return session.to_owned();
    }
    if shell_only || herdr_address.is_some() {
        return String::new();
    }
    project_cli_tool.map(str::trim).unwrap_or_default().to_owned()
}

#[derive(Clone, Copy)]
struct SplitDrag {
    split: SplitId,
    axis: SplitAxis,
    bounds: Bounds<Pixels>,
}

#[derive(Clone)]
struct WorkspaceGroupDrag {
    id: WorkspaceGroupId,
    title: String,
    cli_tools: Vec<String>,
    theme: Theme,
}

impl gpui::Render for WorkspaceGroupDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(30.))
            .px(px(11.))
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
            .child(cli_brand_stack(
                &self.cli_tools,
                15.,
                18.,
                12.,
                3,
                self.theme,
            ))
            .child(self.title.clone())
    }
}

#[derive(Clone)]
struct PaneDrag {
    pane: PaneId,
    tab: TabId,
    title: String,
    cli_tool: String,
    theme: Theme,
}

impl gpui::Render for PaneDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(28.))
            .px(px(10.))
            .rounded(px(8.))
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
            .child(cli_brand_logo(&self.cli_tool, 14., self.theme))
            .child(self.title.clone())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CloseConfirmTarget {
    Workspace(WorkspaceGroupId),
    Pane(TabId),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CloseConfirmPopover {
    target: CloseConfirmTarget,
    position: Point<Pixels>,
    pane_count: usize,
}

struct TabTooltip {
    title: String,
    pane_count: Option<usize>,
    cwd: Option<String>,
    status: Option<AgentStatus>,
    duration: Option<String>,
    herdr_address: Option<String>,
    theme: Theme,
}

impl gpui::Render for TabTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let teal = t.teal;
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
            .when_some(self.pane_count, |s, count| {
                s.child(
                    div()
                        .text_size(px(10.))
                        .text_color(t.text_secondary)
                        .child(match crate::i18n::current_locale() {
                            crate::i18n::Locale::En => format!("{count} panes"),
                            crate::i18n::Locale::ZhTw => format!("{count} 個窗格"),
                            crate::i18n::Locale::Ja => format!("{count} ペイン"),
                            crate::i18n::Locale::ZhCn => format!("{count} 个窗格"),
                        }),
                )
            })
            .when_some(self.cwd.clone(), |s, cwd| {
                s.child(
                    div()
                        .text_size(px(10.))
                        .text_color(t.text_secondary)
                        .child(cwd),
                )
            })
            .when_some(self.herdr_address.clone(), |s, addr| {
                s.child(div().text_size(px(10.)).text_color(teal).child(
                    match crate::i18n::current_locale() {
                        crate::i18n::Locale::En => format!(
                            "Herdr: {addr} (closing tab detaches view; session stays alive)"
                        ),
                        crate::i18n::Locale::ZhTw => format!(
                            "Herdr 編排：{addr}（關閉分頁僅中斷檢視，背景保活）"
                        ),
                        crate::i18n::Locale::Ja => format!(
                            "Herdr：{addr}（タブを閉じてもバックグラウンドで維持）"
                        ),
                        crate::i18n::Locale::ZhCn => format!(
                            "Herdr 编排：{addr}（关闭标签仅断开视图，后台保活）"
                        ),
                    },
                ))
            })
            .when_some(self.status, |s, status| {
                let color: Hsla = rgb(status.color_hex()).into();
                s.child(
                    div().text_size(px(10.)).text_color(color).child(format!(
                        "{}{}",
                        crate::i18n::tr(if status == AgentStatus::Done {
                            "已完成"
                        } else {
                            status.label()
                        }),
                        self.duration
                            .as_ref()
                            .map_or_else(String::new, |duration| format!(" · {duration}")),
                    )),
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
        crate::i18n::tr(match self {
            Self::Left => "向左分屏",
            Self::Right => "向右分屏",
            Self::Top => "向上分屏",
            Self::Bottom => "向下分屏",
            Self::Center => "合并到此窗格",
        })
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
pub(crate) struct TabMenu {
    tab: TabId,
    pane: PaneId,
    position: Point<Pixels>,
}

#[derive(Clone, Copy)]
pub(crate) struct PaneMenu {
    pane: PaneId,
    position: Point<Pixels>,
}

#[derive(Clone)]
pub(crate) struct HerdrMenu {
    pub term: HerdrTerminalInfo,
    pub position: Point<Pixels>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum HerdrRestoreAction {
    Attach {
        address: String,
        cwd: Option<String>,
        cli_tool: String,
        project_id: String,
        title: String,
        shell_only: bool,
        startup_cmd: Option<String>,
    },
    Project {
        project_id: String,
        use_herdr: bool,
    },
    Shell {
        use_herdr: bool,
    },
}

fn herdr_agent_matches_project(agent: &str, project_cli_tool: &str) -> bool {
    let agent = agent.trim();
    if agent.is_empty() {
        return false;
    }
    let Some(agent_preset) = cm_core::presets::find_preset(agent) else {
        return false;
    };
    if agent_preset.id.is_empty() {
        return false;
    }
    cm_core::presets::find_preset(project_cli_tool)
        .is_some_and(|project_preset| project_preset.id == agent_preset.id)
}

fn resolve_herdr_restore_action(
    saved: &SavedTab,
    live: Option<&HerdrTerminalInfo>,
    project: Option<(&str, bool)>,
    herdr_available: bool,
    project_already_claimed: bool,
) -> HerdrRestoreAction {
    if let (Some(address), Some(live)) = (saved.herdr_address.as_ref(), live) {
        let cli_tool = live
            .agent
            .trim()
            .is_empty()
            .then(|| saved.cli_tool.clone().unwrap_or_default())
            .unwrap_or_else(|| live.agent.clone());
        return HerdrRestoreAction::Attach {
            address: address.clone(),
            cwd: live
                .cwd
                .as_ref()
                .filter(|cwd| !cwd.trim().is_empty())
                .cloned()
                .or_else(|| saved.cwd.clone()),
            cli_tool,
            project_id: if saved.shell_only {
                String::new()
            } else {
                saved.project_id.clone().unwrap_or_default()
            },
            title: saved.title.clone(),
            shell_only: saved.shell_only,
            startup_cmd: saved.startup_cmd.clone(),
        };
    }
    let prefer_herdr = saved.herdr_address.is_some() && herdr_available;
    if !saved.shell_only
        && !project_already_claimed
        && let Some((project_id, project_use_herdr)) = project
    {
        HerdrRestoreAction::Project {
            project_id: project_id.to_owned(),
            use_herdr: (project_use_herdr && herdr_available) || prefer_herdr,
        }
    } else {
        HerdrRestoreAction::Shell {
            use_herdr: prefer_herdr,
        }
    }
}

fn build_restored_split_startup_cmd(
    detected_cmd: Option<&str>,
    cli_tool: &str,
    session_id: Option<&str>,
) -> Option<String> {
    let detected = detected_cmd.map(str::trim).filter(|s| !s.is_empty());
    let session_id = session_id.map(str::trim).filter(|s| !s.is_empty());
    let inferred_head = detected.and_then(|cmd| {
        if let Some(after) = cmd.strip_prefix('"') {
            after.split('"').next()
        } else if let Some(after) = cmd.strip_prefix('\'') {
            after.split('\'').next()
        } else {
            cmd.split_whitespace().next()
        }
    });
    let preset = cm_core::presets::find_preset(cli_tool)
        .filter(|p| !p.id.is_empty())
        .or_else(|| inferred_head.and_then(cm_core::presets::find_preset).filter(|p| !p.id.is_empty()));

    if let Some(cmd) = detected {
        let already_resumes = history_timeline::extract_resume_session_id(&[cmd.to_owned()])
            .is_some()
            || cmd.split_whitespace().any(|tok| {
                matches!(tok, "--continue" | "-c" | "resume" | "fork")
                    || tok.starts_with("--resume")
                    || tok.starts_with("--conversation")
            });
        if already_resumes || session_id.is_none() {
            return Some(if preset.is_some_and(|p| p.id == "codex") {
                cm_core::model::ensure_codex_no_daemon(cmd.to_owned())
            } else {
                cmd.to_owned()
            });
        }
        let sid = session_id?;
        return Some(match preset.map(|p| p.id) {
            Some("codex") => {
                let normalized = cm_core::model::ensure_codex_no_daemon(cmd.to_owned());
                if let Some(rest) = normalized.strip_prefix("codex --no-daemon") {
                    let rest = rest.trim();
                    if rest.is_empty() {
                        format!("codex --no-daemon resume {sid}")
                    } else {
                        format!("codex --no-daemon resume {rest} {sid}")
                    }
                } else {
                    format!("{normalized} resume {sid}")
                }
            }
            Some("claude") => format!("{cmd} --resume {sid}"),
            Some("agy") => format!("{cmd} --conversation={sid}"),
            _ => cmd.to_owned(),
        });
    }

    let preset = preset?;
    match (preset.id, session_id) {
        ("codex", Some(sid)) => Some(format!("codex --no-daemon resume {sid}")),
        ("codex", None) => Some("codex --no-daemon".into()),
        ("claude", Some(sid)) => Some(format!("claude --resume {sid}")),
        ("claude", None) => Some("claude".into()),
        ("agy", Some(sid)) => Some(format!("agy --conversation={sid}")),
        ("agy", None) => Some("agy".into()),
        (_, _) => {
            let cmd = preset.command.trim();
            (!cmd.is_empty()).then(|| cmd.to_owned())
        }
    }
}

#[derive(Default)]
enum HistoryTimelineState {
    #[default]
    Idle,
    Loading {
        tab: TabId,
    },
    Loaded {
        tab: TabId,
        result: HistoricalTimelineResult,
        expanded: Option<usize>,
    },
    Error {
        tab: TabId,
        message: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RightDrawerTab {
    Timeline,
    Files,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct WorkspaceGroupId(pub u64);

pub(crate) struct WorkspaceGroup {
    pub id: WorkspaceGroupId,
    pub layout: LayoutManager,
    pub maximized: Option<PaneId>,
    pub broadcast_input: bool,
}

impl WorkspaceGroup {
    fn visible_active_tabs(&self) -> Vec<TabId> {
        if let Some(pane) = self.maximized {
            return self.layout.root().active_tab(pane).into_iter().collect();
        }
        let mut panes = Vec::new();
        collect_visible_pane_tabs(self.layout.root(), &mut panes);
        panes.into_iter().filter_map(|(_, tab)| tab).collect()
    }
}

pub(crate) struct WorkspaceHost {
    pub workspaces: Vec<WorkspaceGroup>,
    pub active_workspace: usize,
    tabs: HashMap<TabId, TerminalTab>,
    next_id: u64,
    dragging: Option<SplitDrag>,
    split_bounds: Arc<Mutex<HashMap<SplitId, Bounds<Pixels>>>>,
    pane_bounds: Arc<Mutex<HashMap<PaneId, Bounds<Pixels>>>>,
    tab_drop: Option<(PaneId, TabDropZone)>,
    pub(crate) tab_menu: Option<TabMenu>,
    pub(crate) pane_menu: Option<PaneMenu>,
    pub(crate) close_confirm: Option<CloseConfirmPopover>,
    pub herdr_menu: Option<HerdrMenu>,
    pub herdr_group_menu: Option<Point<Pixels>>,
    pub(crate) subagent_drawer_tab: Option<TabId>,
    pub(crate) agents_popover_open: bool,
    pub right_drawer: Option<RightDrawerTab>,
    pub file_explorer: FileExplorerState,
    pub(crate) inline_preview: Option<crate::modals::FilePreviewState>,
    pub(crate) file_tree_scroll: gpui::ScrollHandle,
    pub saved_session: Option<WorkspaceSessionSnapshot>,
    pending_restore_tabs: HashMap<TabId, SavedTab>,
    restore_in_progress: bool,
    timeline_filter: Option<TimelineKind>,
    history_timeline: HistoryTimelineState,
    process_memory_bytes: Option<u64>,
    pub find_open: bool,
    find_pending: bool,
    find_pending_text: Option<String>,
    pub find_input: Option<Entity<TextInput>>,
    _find_sub: Option<Subscription>,
    hook_server: Option<AgentHookServer>,
    pub(crate) cwd_git_cache: HashMap<PathBuf, Option<String>>,
    viewport_size: (f32, f32),
    pub external_ids: HashSet<String>,
    pub herdr_bin: Option<PathBuf>,
    herdr_refreshing: bool,
    herdr_snapshot_ready: bool,
    pending_restore: bool,
    pub herdr_server: HerdrServerInfo,
    pub herdr_terminals: Vec<HerdrTerminalInfo>,
    pub herdr_section_collapsed: bool,
    pub herdr_collapsed_groups: HashSet<String>,
    pub herdr_update_state: HerdrUpdateState,
    zoom: f32,
    focus_pending: bool,
    pub modal_focus_pending: bool,
}

impl Default for WorkspaceHost {
    fn default() -> Self {
        Self {
            workspaces: Vec::new(),
            active_workspace: 0,
            tabs: HashMap::new(),
            next_id: 1,
            dragging: None,
            split_bounds: Arc::default(),
            pane_bounds: Arc::default(),
            tab_drop: None,
            tab_menu: None,
            pane_menu: None,
            close_confirm: None,
            herdr_menu: None,
            herdr_group_menu: None,
            subagent_drawer_tab: None,
            agents_popover_open: false,
            right_drawer: None,
            file_explorer: FileExplorerState::default(),
            inline_preview: None,
            file_tree_scroll: gpui::ScrollHandle::new(),
            saved_session: None,
            pending_restore_tabs: HashMap::new(),
            restore_in_progress: false,
            timeline_filter: None,
            history_timeline: HistoryTimelineState::Idle,
            process_memory_bytes: current_process_memory_bytes(),
            find_open: false,
            find_pending: false,
            find_pending_text: None,
            find_input: None,
            _find_sub: None,
            hook_server: None,
            cwd_git_cache: HashMap::new(),
            viewport_size: (1200., 760.),
            external_ids: HashSet::new(),
            herdr_bin: None,
            herdr_refreshing: false,
            herdr_snapshot_ready: false,
            pending_restore: false,
            herdr_server: HerdrServerInfo::default(),
            herdr_terminals: Vec::new(),
            herdr_section_collapsed: false,
            herdr_collapsed_groups: HashSet::new(),
            herdr_update_state: HerdrUpdateState::Idle,
            zoom: 0.,
            focus_pending: false,
            modal_focus_pending: false,
        }
    }
}

impl WorkspaceHost {
    fn id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
    pub(crate) fn current_group(&self) -> Option<&WorkspaceGroup> {
        self.workspaces.get(self.active_workspace)
    }

    pub(crate) fn current_group_mut(&mut self) -> Option<&mut WorkspaceGroup> {
        self.workspaces.get_mut(self.active_workspace)
    }

    fn layout(&self) -> &LayoutManager {
        &self.current_group().expect("active workspace group").layout
    }

    fn layout_mut(&mut self) -> &mut LayoutManager {
        &mut self
            .current_group_mut()
            .expect("active workspace group")
            .layout
    }

    fn focus_pane_in_owner(&mut self, pane: PaneId) -> bool {
        let Some(group_index) = self.find_pane_group(pane) else {
            return false;
        };
        self.active_workspace = group_index;
        self.workspaces[group_index].layout.focus_pane(pane).is_ok()
    }

    fn prune_stale_layout_bounds(&self) {
        let mut live_panes = HashSet::new();
        let mut live_splits = HashSet::new();
        for group in &self.workspaces {
            collect_layout_ids(group.layout.root(), &mut live_panes, &mut live_splits);
        }
        if let Ok(mut map) = self.pane_bounds.lock() {
            map.retain(|id, _| live_panes.contains(id));
        }
        if let Ok(mut map) = self.split_bounds.lock() {
            map.retain(|id, _| live_splits.contains(id));
        }
    }

    fn active(&self) -> Option<TabId> {
        let group = self.current_group()?;
        group.layout.root().active_tab(group.layout.focused_pane())
    }

    fn reset_single_pane_broadcast(&mut self) {
        for group in &mut self.workspaces {
            if group.layout.root().leaf_count() <= 1 {
                group.broadcast_input = false;
            }
        }
    }

    fn broadcast_targets(&self, source: TabId) -> Vec<TabId> {
        let Some(group) = self.current_group() else {
            return Vec::new();
        };
        if !group.broadcast_input || group.layout.root().leaf_count() <= 1
            || self.active() != Some(source)
        {
            return Vec::new();
        }
        let visible = group.visible_active_tabs();
        if !visible.contains(&source) {
            return Vec::new();
        }
        visible.into_iter().filter(|tab| *tab != source).collect()
    }

    pub(crate) fn find_tab_group(&self, tab: TabId) -> Option<usize> {
        self.workspaces
            .iter()
            .position(|group| group.layout.root().find_tab(tab).is_some())
    }

    pub(crate) fn find_pane_group(&self, pane: PaneId) -> Option<usize> {
        self.workspaces
            .iter()
            .position(|group| group.layout.root().contains_pane(pane))
    }

    fn ensure_active_group(&mut self) -> usize {
        if self.workspaces.is_empty() {
            return self.create_new_workspace_group().0;
        }
        self.active_workspace = self.active_workspace.min(self.workspaces.len() - 1);
        self.active_workspace
    }

    fn create_new_workspace_group(&mut self) -> (usize, PaneId) {
        let id = WorkspaceGroupId(self.id());
        let pane = PaneId(self.id());
        let index = self.workspaces.len();
        self.workspaces.push(WorkspaceGroup {
            id,
            layout: LayoutManager::new(pane),
            maximized: None,
            broadcast_input: false,
        });
        self.active_workspace = index;
        (index, pane)
    }

    fn remove_workspace_group(&mut self, index: usize) -> Option<WorkspaceGroup> {
        if index >= self.workspaces.len() {
            return None;
        }
        let removed = self.workspaces.remove(index);
        if self.workspaces.is_empty() {
            self.active_workspace = 0;
        } else if self.active_workspace > index {
            self.active_workspace -= 1;
        } else if self.active_workspace >= self.workspaces.len() {
            self.active_workspace = self.workspaces.len() - 1;
        }
        Some(removed)
    }

    fn close_layout_tab(&mut self, tab: TabId) {
        let Some(index) = self.find_tab_group(tab) else {
            return;
        };
        let group = &mut self.workspaces[index];
        let _ = group.layout.close_tab(tab);
        if group
            .maximized
            .is_some_and(|pane| !group.layout.root().contains_pane(pane))
        {
            group.maximized = None;
        }
        if group.layout.root().tab_count() == 0 {
            self.remove_workspace_group(index);
        }
        self.reset_single_pane_broadcast();
    }

    fn split_active_pane(&mut self, axis: SplitAxis) -> Option<PaneId> {
        let index = self.ensure_active_group();
        if self.workspaces[index].layout.root().tab_count() == 0 {
            return Some(self.workspaces[index].layout.focused_pane());
        }
        let split = SplitId(self.id());
        let pane = PaneId(self.id());
        let group = &mut self.workspaces[index];
        group.layout.split_pane(axis, split, pane).ok()?;
        group.layout.focus_pane(pane).ok()?;
        group.maximized = None;
        Some(pane)
    }

    fn move_tab_to_edge(&mut self, tab: TabId, target: PaneId, edge: DropEdge) -> bool {
        let Some(source_index) = self.find_tab_group(tab) else {
            return false;
        };
        let Some(target_index) = self.find_pane_group(target) else {
            return false;
        };
        let target_id = self.workspaces[target_index].id;
        let split = SplitId(self.id());
        let pane = PaneId(self.id());
        if source_index != target_index
            && self.workspaces[target_index]
                .layout
                .open_tab_in_pane(target, tab)
                .is_err()
        {
            return false;
        }
        let changed = self.workspaces[target_index]
            .layout
            .split_existing_tab_to_edge(tab, target, edge, split, pane)
            .unwrap_or(false);
        if !changed {
            if source_index != target_index {
                let _ = self.workspaces[target_index].layout.close_tab(tab);
            }
            return false;
        }
        if source_index != target_index {
            let _ = self.workspaces[source_index].layout.close_tab(tab);
            if self.workspaces[source_index].layout.root().tab_count() == 0 {
                self.remove_workspace_group(source_index);
            } else if self.workspaces[source_index].maximized.is_some_and(|pane| {
                !self.workspaces[source_index]
                    .layout
                    .root()
                    .contains_pane(pane)
            }) {
                self.workspaces[source_index].maximized = None;
            }
        }
        self.active_workspace = self
            .workspaces
            .iter()
            .position(|group| group.id == target_id)
            .unwrap_or(0);
        self.set_maximized(None);
        self.reset_single_pane_broadcast();
        true
    }

    /// Detach a single pane (and its active tab) out of a multi-pane workspace into its own top-level tab.
    fn detach_pane_to_new_workspace(&mut self, pane: PaneId) -> Option<WorkspaceGroupId> {
        let source_index = self.find_pane_group(pane)?;
        if self.workspaces[source_index].layout.root().leaf_count() <= 1 {
            return None;
        }
        let tabs: Vec<TabId> = self.workspaces[source_index]
            .layout
            .root()
            .tabs(pane)?
            .to_vec();
        if tabs.is_empty() {
            return None;
        }
        let active_tab = self.workspaces[source_index]
            .layout
            .root()
            .active_tab(pane)
            .unwrap_or(tabs[0]);
        for &tab in &tabs {
            let _ = self.workspaces[source_index].layout.close_tab(tab);
        }
        if self.workspaces[source_index]
            .maximized
            .is_some_and(|p| !self.workspaces[source_index].layout.root().contains_pane(p))
        {
            self.workspaces[source_index].maximized = None;
        }
        let new_group_id = WorkspaceGroupId(self.id());
        let new_pane = PaneId(self.id());
        let mut layout = LayoutManager::new(new_pane);
        for &tab in &tabs {
            let _ = layout.open_tab_in_pane(new_pane, tab);
        }
        let _ = layout.activate_tab(active_tab);
        let insert_at = (source_index + 1).min(self.workspaces.len());
        self.workspaces.insert(
            insert_at,
            WorkspaceGroup {
                id: new_group_id,
                layout,
                maximized: None,
                broadcast_input: false,
            },
        );
        self.active_workspace = insert_at;
        self.reset_single_pane_broadcast();
        Some(new_group_id)
    }

    /// Unsplit an entire multi-pane workspace back into individual top-level tabs.
    fn unsplit_workspace_to_tabs(&mut self, group_index: usize) -> usize {
        let Some(group) = self.workspaces.get(group_index) else {
            return 0;
        };
        if group.layout.root().leaf_count() <= 1 {
            return 0;
        }
        let mut all_tabs = Vec::new();
        collect_pane_tabs(group.layout.root(), &mut all_tabs);
        if all_tabs.len() <= 1 {
            return 0;
        }
        let focused_tab = group.layout.root().active_tab(group.layout.focused_pane());
        self.workspaces.remove(group_index);
        let mut target_active = group_index;
        let count = all_tabs.len();
        for (offset, tab) in all_tabs.into_iter().enumerate() {
            let new_group_id = WorkspaceGroupId(self.id());
            let new_pane = PaneId(self.id());
            let mut layout = LayoutManager::new(new_pane);
            let _ = layout.open_tab_in_pane(new_pane, tab);
            let _ = layout.activate_tab(tab);
            let pos = group_index + offset;
            self.workspaces.insert(
                pos,
                WorkspaceGroup {
                    id: new_group_id,
                    layout,
                    maximized: None,
                    broadcast_input: false,
                },
            );
            if Some(tab) == focused_tab {
                target_active = pos;
            }
        }
        self.active_workspace = target_active.min(self.workspaces.len().saturating_sub(1));
        count
    }

    fn reorder_group(&mut self, source_id: WorkspaceGroupId, target_id: WorkspaceGroupId) {
        let Some(source_index) = self
            .workspaces
            .iter()
            .position(|group| group.id == source_id)
        else {
            return;
        };
        let Some(target_index) = self
            .workspaces
            .iter()
            .position(|group| group.id == target_id)
        else {
            return;
        };
        if source_index == target_index {
            return;
        }
        let active_id = self.current_group().map(|group| group.id);
        let group = self.workspaces.remove(source_index);
        self.workspaces.insert(target_index, group);
        if let Some(active_id) = active_id {
            self.active_workspace = self
                .workspaces
                .iter()
                .position(|group| group.id == active_id)
                .unwrap_or(0);
        }
    }

    fn session_snapshot(
        &self,
        sidebar_hidden: bool,
        read_tab: &mut impl FnMut(TabId) -> Option<SavedTab>,
    ) -> Option<WorkspaceSessionSnapshot> {
        let mut workspaces = Vec::new();
        let mut active_workspace_index = 0;
        for (index, group) in self.workspaces.iter().enumerate() {
            let mut leaf_index = 0;
            let mut focused_pane_index = 0;
            let Some(root) = save_pane_node(
                group.layout.root(),
                group.layout.focused_pane(),
                &mut leaf_index,
                &mut focused_pane_index,
                read_tab,
            ) else {
                continue;
            };
            if root.tab_count() == 0 {
                continue;
            }
            if index == self.active_workspace {
                active_workspace_index = workspaces.len();
            }
            workspaces.push(SavedWorkspaceTab {
                root,
                focused_pane_index,
            });
        }
        (!workspaces.is_empty()).then(|| {
            WorkspaceSessionSnapshot::new_v2(workspaces, active_workspace_index, sidebar_hidden)
        })
    }

    fn restore_session_layouts(
        &mut self,
        snapshot: &WorkspaceSessionSnapshot,
    ) -> Vec<(PaneId, TabId, SavedTab)> {
        let mut workspaces = Vec::new();
        let mut launches = Vec::new();
        for saved in &snapshot.workspaces {
            let (layout, group_launches) =
                restore_pane_layout(&saved.root, saved.focused_pane_index, &mut self.next_id);
            workspaces.push(WorkspaceGroup {
                id: WorkspaceGroupId(self.id()),
                layout,
                maximized: None,
                broadcast_input: false,
            });
            launches.extend(group_launches);
        }
        self.workspaces = workspaces;
        self.active_workspace = snapshot
            .active_workspace_index
            .min(self.workspaces.len().saturating_sub(1));
        self.pending_restore_tabs = launches
            .iter()
            .map(|(_, tab, saved)| (*tab, saved.clone()))
            .collect();
        launches
    }

    fn maximized(&self) -> Option<PaneId> {
        self.current_group().and_then(|group| group.maximized)
    }

    fn set_maximized(&mut self, pane: Option<PaneId>) {
        if let Some(group) = self.current_group_mut() {
            group.maximized = pane;
        }
    }
    pub fn hook_port(&self) -> Option<u16> {
        self.hook_server.as_ref().map(|s| s.port)
    }

    pub(crate) fn dismiss_close_confirm(&mut self) -> bool {
        self.close_confirm.take().is_some()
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

pub(crate) fn right_drawer_bounds(
    viewport_w: f32,
    left_sidebar_w: f32,
    is_preview: bool,
) -> (f32, f32) {
    let min_w = if is_preview { 320.0 } else { 250.0 };
    let available_max = (viewport_w - left_sidebar_w - 340.0).min(viewport_w * 0.62);
    let max_w = available_max.max(min_w);
    (min_w, max_w)
}

impl AppView {
    pub(crate) fn running_project_tab(
        &self,
        project_id: &str,
        cx: &Context<Self>,
    ) -> Option<TabId> {
        self.workspace
            .tabs
            .iter()
            .filter(|(_, entry)| {
                let view = entry.view.read(cx);
                view.request.project_id == project_id && view.running()
            })
            .map(|(tab, _)| *tab)
            .chain(
                self.workspace
                    .pending_restore_tabs
                    .iter()
                    .filter_map(|(tab, saved)| {
                        (saved.project_id.as_deref() == Some(project_id)).then_some(*tab)
                    }),
            )
            .min()
    }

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
                            .filter(|id| this.workspace.tabs.contains_key(id));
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
                view.click_move_cursor = settings.click_move_cursor.clone();
                view.sync_theme_colors();
                cx.notify();
            });
        }
    }

    pub fn shutdown_terminals(&mut self, cx: &mut Context<Self>) {
        self.discover_split_pane_sessions_sync(cx);
        self.save_workspace_session(cx);
        if let Some(cancel) = self.update_cancel.take() {
            cancel.store(true, std::sync::atomic::Ordering::Release);
        }
        self.workspace.hook_server = None;
        for entry in self.workspace.tabs.values() {
            entry.view.update(cx, |view, cx| view.shutdown(cx));
        }
        self.workspace.tabs.clear();
        self.workspace.pending_restore_tabs.clear();
        self.workspace.workspaces.clear();
        self.workspace.active_workspace = 0;
    }

    fn collect_claimed_session_ids(&self, cx: &Context<Self>) -> HashSet<String> {
        let mut claimed = HashSet::new();
        for entry in self.workspace.tabs.values() {
            let view = entry.view.read(cx);
            if let Some(id) = view
                .detected_session_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                claimed.insert(id.to_ascii_lowercase());
            }
            if let Some(cmd) = view.detected_startup_cmd.as_deref()
                && let Some(id) = history_timeline::extract_resume_session_id(&[cmd.to_owned()])
            {
                claimed.insert(id.to_ascii_lowercase());
            }
            if !view.request.shell_only
                && !view.request.project_id.is_empty()
                && let Some(project) = self.state.project(&view.request.project_id)
                && let Some(cmd) = project.build_effective_startup_cmd()
                && let Some(id) = history_timeline::extract_resume_session_id(&[cmd])
            {
                claimed.insert(id.to_ascii_lowercase());
            }
        }
        claimed
    }

    fn discover_split_pane_sessions_sync(&mut self, cx: &mut Context<Self>) {
        let mut claimed = self.collect_claimed_session_ids(cx);
        let candidates: Vec<(TabId, PathBuf, String, Option<SystemTime>)> = self
            .workspace
            .tabs
            .iter()
            .filter_map(|(&tab, entry)| {
                let view = entry.view.read(cx);
                if !view.request.shell_only || view.detected_session_id.is_some() {
                    return None;
                }
                if view.detected_startup_cmd.as_deref().is_some_and(|cmd| {
                    history_timeline::extract_resume_session_id(&[cmd.to_owned()]).is_some()
                }) {
                    return None;
                }
                if view.request.herdr_address.is_none()
                    && view.cli_launched_at.is_some_and(|t| {
                        t.elapsed().is_ok_and(|elapsed| elapsed > Duration::from_secs(5))
                    })
                    && view.is_idle_at_bare_shell_prompt()
                {
                    return None;
                }
                let preset = cm_core::presets::find_preset(&view.request.cli_tool)?;
                if !matches!(preset.id, "codex" | "claude" | "agy") {
                    return None;
                }
                let cwd = view.request.spec.cwd.clone()?;
                Some((tab, cwd, preset.id.to_owned(), view.cli_launched_at))
            })
            .collect();
        for (tab, cwd, cli_tool, launched_at) in candidates {
            if let Some(found) = history_timeline::discover_unclaimed_session_id(
                &cwd,
                &cli_tool,
                launched_at,
                &claimed,
            ) {
                claimed.insert(found.to_ascii_lowercase());
                if let Some(entry) = self.workspace.tabs.get(&tab) {
                    entry.view.update(cx, |view, _| {
                        view.detected_session_id = Some(found);
                    });
                }
            }
        }
    }

    fn probe_split_pane_session_async(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let Some(entry) = self.workspace.tabs.get(&tab) else {
            return;
        };
        let (cwd, cli_tool, launched_at) = {
            let view = entry.view.read(cx);
            if !view.request.shell_only || view.detected_session_id.is_some() {
                return;
            }
            if view.detected_startup_cmd.as_deref().is_some_and(|cmd| {
                history_timeline::extract_resume_session_id(&[cmd.to_owned()]).is_some()
            }) {
                return;
            }
            if view
                .last_session_probe
                .is_some_and(|last| last.elapsed() < Duration::from_secs(15))
            {
                return;
            }
            let Some(preset) = cm_core::presets::find_preset(&view.request.cli_tool) else {
                return;
            };
            if !matches!(preset.id, "codex" | "claude" | "agy") {
                return;
            }
            let Some(cwd) = view.request.spec.cwd.clone() else {
                return;
            };
            (cwd, preset.id.to_owned(), view.cli_launched_at)
        };
        entry.view.update(cx, |view, _| {
            view.last_session_probe = Some(Instant::now());
        });
        let claimed = self.collect_claimed_session_ids(cx);
        let worker = cx.background_executor().spawn(async move {
            history_timeline::discover_unclaimed_session_id(&cwd, &cli_tool, launched_at, &claimed)
        });
        cx.spawn(async move |this, cx| {
            let Some(found) = worker.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let claimed_now = this.collect_claimed_session_ids(cx);
                if claimed_now.contains(&found.to_ascii_lowercase()) {
                    return;
                }
                if let Some(entry) = this.workspace.tabs.get(&tab) {
                    let mut updated = false;
                    entry.view.update(cx, |view, _| {
                        if view.request.shell_only && view.detected_session_id.is_none() {
                            view.detected_session_id = Some(found);
                            updated = true;
                        }
                    });
                    if updated {
                        this.save_workspace_session(cx);
                    }
                }
            });
        })
        .detach();
    }

    pub fn save_workspace_session(&mut self, cx: &Context<Self>) {
        let Some(snapshot) = self
            .workspace
            .session_snapshot(self.sidebar_hidden, &mut |tab| {
                if let Some(saved) = self.workspace.pending_restore_tabs.get(&tab) {
                    return Some(saved.clone());
                }
                let entry = self.workspace.tabs.get(&tab)?;
                let view = entry.view.read(cx);
                let project = self.state.project(&view.request.project_id);
                let herdr_address = view.request.herdr_address.clone();
                let shell_only = view.request.shell_only
                    || project.is_none()
                    || (herdr_address.is_none()
                        && view.request.cli_tool.trim().is_empty()
                        && project.is_some_and(|project| {
                            project.build_effective_startup_cmd().is_some()
                        }));
                let local_exited_to_shell = shell_only
                    && herdr_address.is_none()
                    && view.cli_launched_at.is_some_and(|t| {
                        t.elapsed().is_ok_and(|elapsed| elapsed > Duration::from_secs(5))
                    })
                    && view.is_idle_at_bare_shell_prompt();
                let cli_tool = (!local_exited_to_shell && !view.request.cli_tool.trim().is_empty())
                    .then(|| view.request.cli_tool.clone());
                let startup_cmd = if shell_only && !local_exited_to_shell {
                    build_restored_split_startup_cmd(
                        view.detected_startup_cmd.as_deref(),
                        cli_tool.as_deref().unwrap_or_default(),
                        view.detected_session_id.as_deref(),
                    )
                } else {
                    None
                };
                Some(SavedTab {
                    project_id: (!shell_only && !view.request.project_id.is_empty())
                        .then(|| view.request.project_id.clone()),
                    cwd: view
                        .request
                        .spec
                        .cwd
                        .as_ref()
                        .map(|cwd| cwd.to_string_lossy().into_owned()),
                    title: display_tab_title(
                        project.map(|project| project.name.as_str()),
                        &view.request.title,
                    ),
                    shell_only,
                    herdr_address,
                    cli_tool,
                    startup_cmd,
                })
            })
        else {
            // Preserve the last useful workspace when the final live tab closes.
            return;
        };
        if snapshot.save(self.state.paths.session_path()).is_ok() {
            self.workspace.saved_session = Some(snapshot);
        }
    }

    pub fn restore_saved_workspace(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.workspace.saved_session.clone() else {
            return;
        };
        if !self.workspace.workspaces.is_empty()
            || self.workspace.restore_in_progress
            || snapshot.tab_count() == 0
        {
            return;
        }
        if self.workspace.herdr_refreshing {
            self.workspace.pending_restore = true;
            return;
        }
        self.workspace.pending_restore = false;
        if !self.workspace.herdr_snapshot_ready {
            let bin = self.workspace.herdr_bin.clone();
            if let Some(bin) = bin {
                self.workspace.herdr_refreshing = true;
                self.workspace.pending_restore = true;
                let worker_bin = bin.clone();
                let worker = cx.background_executor().spawn(async move {
                    herdr_bridge::refresh_herdr_snapshot(Some(&worker_bin))
                });
                cx.spawn(async move |this, cx| {
                    let (server, terminals) = worker.await;
                    let _ = this.update(cx, |this, cx| {
                        this.workspace.herdr_refreshing = false;
                        this.workspace.herdr_snapshot_ready = true;
                        this.workspace.herdr_server = server;
                        this.workspace.herdr_terminals = terminals;
                        if std::mem::take(&mut this.workspace.pending_restore) {
                            this.restore_saved_workspace(cx);
                        }
                    });
                })
                .detach();
                return;
            }
        }
        let launches = self.workspace.restore_session_layouts(&snapshot);
        self.sidebar_hidden = snapshot.sidebar_hidden;
        self.workspace.restore_in_progress = true;
        let (herdr_launches, ordinary_launches): (Vec<_>, Vec<_>) = launches
            .into_iter()
            .partition(|(_, _, saved)| saved.herdr_address.is_some());
        let mut claimed_startup_projects = HashSet::new();
        for (pane, tab_id, saved) in ordinary_launches {
            let project = (!saved.shell_only)
                .then(|| {
                    saved
                        .project_id
                        .as_deref()
                        .and_then(|id| self.state.project(id).cloned())
                })
                .flatten()
                .filter(|project| {
                    if project.build_effective_startup_cmd().is_some() {
                        claimed_startup_projects.insert(project.id.clone())
                    } else {
                        true
                    }
                });
            if let Some(project) = project.as_ref().filter(|project| project.use_herdr) {
                self.launch_in_herdr_for_restore(&project.id, pane, tab_id, cx);
                continue;
            }
            let request = if let Some(project) = project {
                self.project_terminal_request(&project)
            } else {
                self.saved_shell_request(&saved)
            };
            match request {
                Ok(request) => self.open_embedded_with_id_in_pane(tab_id, request, pane, false, cx),
                Err(error) => {
                    self.fail_restored_tab(tab_id, error, cx);
                }
            }
        }
        if !herdr_launches.is_empty() {
            self.restore_herdr_workspace_tabs(herdr_launches, claimed_startup_projects, cx);
            return;
        }
        self.finish_workspace_restore(cx);
        cx.notify();
    }

    fn restore_herdr_workspace_tabs(
        &mut self,
        launches: Vec<(PaneId, TabId, SavedTab)>,
        mut claimed_startup_projects: HashSet<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(bin) = self
            .workspace
            .herdr_bin
            .clone()
            .or_else(herdr_bridge::find_herdr_core)
        else {
            for (pane, tab, saved) in launches {
                self.restore_herdr_fallback(
                    pane,
                    tab,
                    &saved,
                    false,
                    &mut claimed_startup_projects,
                    cx,
                );
            }
            self.finish_workspace_restore(cx);
            cx.notify();
            return;
        };
        self.workspace.herdr_bin = Some(bin.clone());
        let worker_bin = bin.clone();
        let worker = cx
            .background_executor()
            .spawn(async move { herdr_bridge::refresh_herdr_snapshot(Some(&worker_bin)) });
        cx.spawn(async move |this, cx| {
            let (server, terminals) = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.workspace.herdr_server = server;
                this.workspace.herdr_terminals = terminals.clone();
                let live_by_address: HashMap<String, HerdrTerminalInfo> = terminals
                    .into_iter()
                    .map(|terminal| (terminal.address.clone(), terminal))
                    .collect();

                for (_, _, saved) in &launches {
                    if !saved.shell_only
                        && saved
                            .herdr_address
                            .as_deref()
                            .is_some_and(|address| live_by_address.contains_key(address))
                        && let Some(project_id) = saved.project_id.as_deref()
                        && this
                            .state
                            .project(project_id)
                            .is_some_and(|project| project.build_effective_startup_cmd().is_some())
                    {
                        claimed_startup_projects.insert(project_id.to_owned());
                    }
                }

                for (fallback_pane, tab, saved) in launches {
                    if !this.workspace.pending_restore_tabs.contains_key(&tab) {
                        continue;
                    }
                    let target_pane = this
                        .workspace
                        .find_tab_group(tab)
                        .and_then(|index| {
                            this.workspace.workspaces[index].layout.root().find_tab(tab)
                        })
                        .or_else(|| {
                            this.workspace
                                .find_pane_group(fallback_pane)
                                .map(|_| fallback_pane)
                        });
                    let Some(target_pane) = target_pane else {
                        this.fail_restored_tab(tab, "目标分屏已关闭".into(), cx);
                        continue;
                    };
                    let project_info = saved
                        .project_id
                        .as_deref()
                        .and_then(|project_id| this.state.project(project_id));
                    let project_target =
                        project_info.map(|project| (project.id.as_str(), project.use_herdr));
                    let has_startup_cmd = project_info
                        .is_some_and(|project| project.build_effective_startup_cmd().is_some());
                    let live = saved
                        .herdr_address
                        .as_deref()
                        .and_then(|address| live_by_address.get(address));
                    let already_claimed = live.is_none()
                        && has_startup_cmd
                        && saved
                            .project_id
                            .as_deref()
                            .is_some_and(|id| claimed_startup_projects.contains(id));
                    match resolve_herdr_restore_action(
                        &saved,
                        live,
                        project_target,
                        true,
                        already_claimed,
                    ) {
                        HerdrRestoreAction::Attach {
                            address,
                            cwd,
                            cli_tool,
                            project_id,
                            title,
                            shell_only,
                            startup_cmd,
                        } => {
                            let title = if title.trim().is_empty() {
                                this.herdr_restore_title(
                                    cwd.as_deref(),
                                    &cli_tool,
                                    &address,
                                )
                            } else {
                                title
                            };
                            let request = OpenEmbeddedTerminal {
                                project_id,
                                title,
                                cli_tool,
                                spec: herdr_bridge::build_attach_spec(
                                    &bin,
                                    &address,
                                    cwd.map(PathBuf::from),
                                ),
                                herdr_address: Some(address),
                                shell_only,
                                startup_cmd,
                            };
                            this.open_embedded_with_id_in_pane(
                                tab,
                                request,
                                target_pane,
                                false,
                                cx,
                            );
                        }
                        HerdrRestoreAction::Project {
                            project_id,
                            use_herdr,
                        } => {
                            if has_startup_cmd {
                                claimed_startup_projects.insert(project_id.clone());
                            }
                            if use_herdr {
                                this.launch_in_herdr_for_restore(
                                    &project_id,
                                    target_pane,
                                    tab,
                                    cx,
                                );
                            } else if let Some(project) =
                                this.state.project(&project_id).cloned()
                            {
                                match this.project_terminal_request(&project) {
                                    Ok(request) => this.open_embedded_with_id_in_pane(
                                        tab,
                                        request,
                                        target_pane,
                                        false,
                                        cx,
                                    ),
                                    Err(error) => this.fail_restored_tab(tab, error, cx),
                                }
                            } else {
                                this.launch_herdr_shell_for_restore(&saved, target_pane, tab, cx);
                            }
                        }
                        HerdrRestoreAction::Shell { use_herdr: true } => {
                            this.launch_herdr_shell_for_restore(&saved, target_pane, tab, cx);
                        }
                        HerdrRestoreAction::Shell { use_herdr: false } => {
                            match this.saved_shell_request(&saved) {
                                Ok(request) => this.open_embedded_with_id_in_pane(
                                    tab,
                                    request,
                                    target_pane,
                                    false,
                                    cx,
                                ),
                                Err(error) => this.fail_restored_tab(tab, error, cx),
                            }
                        }
                    }
                }
                this.sync_herdr_tab_statuses(cx);
                this.finish_workspace_restore(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn restore_herdr_fallback(
        &mut self,
        pane: PaneId,
        tab: TabId,
        saved: &SavedTab,
        herdr_available: bool,
        claimed_startup_projects: &mut HashSet<String>,
        cx: &mut Context<Self>,
    ) {
        let project_info = saved
            .project_id
            .as_deref()
            .and_then(|project_id| self.state.project(project_id));
        let project_target =
            project_info.map(|project| (project.id.as_str(), project.use_herdr));
        let has_startup_cmd =
            project_info.is_some_and(|project| project.build_effective_startup_cmd().is_some());
        let already_claimed = has_startup_cmd
            && saved
                .project_id
                .as_deref()
                .is_some_and(|id| claimed_startup_projects.contains(id));
        match resolve_herdr_restore_action(
            saved,
            None,
            project_target,
            herdr_available,
            already_claimed,
        ) {
            HerdrRestoreAction::Project {
                project_id,
                use_herdr,
            } => {
                if has_startup_cmd {
                    claimed_startup_projects.insert(project_id.clone());
                }
                if use_herdr && herdr_available {
                    self.launch_in_herdr_for_restore(&project_id, pane, tab, cx);
                } else {
                    let request = self
                        .state
                        .project(&project_id)
                        .cloned()
                        .ok_or_else(|| "项目已删除".to_owned())
                        .and_then(|project| self.project_terminal_request(&project));
                    match request {
                        Ok(request) => {
                            self.open_embedded_with_id_in_pane(tab, request, pane, false, cx);
                        }
                        Err(error) => self.fail_restored_tab(tab, error, cx),
                    }
                }
            }
            HerdrRestoreAction::Shell { use_herdr: true } if herdr_available => {
                self.launch_herdr_shell_for_restore(saved, pane, tab, cx);
            }
            HerdrRestoreAction::Shell { .. } | HerdrRestoreAction::Attach { .. } => {
                match self.saved_shell_request(saved) {
                    Ok(request) => {
                        self.open_embedded_with_id_in_pane(tab, request, pane, false, cx);
                    }
                    Err(error) => self.fail_restored_tab(tab, error, cx),
                }
            }
        }
    }

    fn herdr_restore_title(&self, cwd: Option<&str>, cli_tool: &str, address: &str) -> String {
        let short_agent = herdr_bridge::short_agent_label(cli_tool);
        let project_specs: Vec<(String, String)> = self
            .state
            .projects
            .iter()
            .map(|project| (self.state.path(project), project.name.clone()))
            .collect();
        let group_specs: Vec<(String, String)> = self
            .state
            .groups
            .iter()
            .map(|group| (group.bound_path.clone(), group.name.clone()))
            .collect();
        let fallback = if short_agent.is_empty() {
            address
        } else {
            short_agent.as_str()
        };
        let (_, title, _) = herdr_bridge::resolve_project_group_label(
            cwd,
            Some(fallback),
            &project_specs,
            &group_specs,
        );
        title
    }

    fn finish_workspace_restore(&mut self, cx: &mut Context<Self>) {
        if !self.workspace.restore_in_progress || !self.workspace.pending_restore_tabs.is_empty() {
            return;
        }
        self.workspace.restore_in_progress = false;
        let count = self.workspace.tabs.len();
        if count > 0 {
            self.message(Ok(format!("已恢复上次工作台（{count} 个标签）")), cx);
            self.restore_terminal_focus(cx);
            self.save_workspace_session(cx);
        }
        cx.notify();
    }

    fn fail_restored_tab(&mut self, tab: TabId, error: String, cx: &mut Context<Self>) {
        if self.workspace.pending_restore_tabs.contains_key(&tab) {
            self.close_terminal(tab, cx);
        }
        self.message(Err(error), cx);
    }

    fn project_terminal_request(&self, project: &Project) -> Result<OpenEmbeddedTerminal, String> {
        let tab = crate::state::external_tab_with_projects(
            project,
            &self.state.groups,
            &self.state.projects,
            &self.state.settings,
        )?;
        let mut spec = build_shell_launch(
            &tab.shell,
            tab.cwd.as_deref(),
            tab.startup_cmd.as_deref(),
            &tab.env_vars,
        )?;
        let history_mode = self.shell_history_mode(Some(&project.id));
        apply_shell_history_isolation(&mut spec, &tab.shell, &history_mode);
        Ok(OpenEmbeddedTerminal {
            project_id: project.id.clone(),
            title: project.name.clone(),
            cli_tool: project.cli_tool.clone(),
            spec,
            herdr_address: None,
            shell_only: false,
            startup_cmd: None,
        })
    }

    fn saved_shell_request(&self, saved: &SavedTab) -> Result<OpenEmbeddedTerminal, String> {
        let shell = if self.state.settings.default_shell.is_empty() {
            "powershell"
        } else {
            &self.state.settings.default_shell
        };
        let cwd = saved
            .cwd
            .as_deref()
            .map(Path::new)
            .filter(|path| path.is_dir())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.default_terminal_cwd());
        let startup_cmd = build_restored_split_startup_cmd(
            saved.startup_cmd.as_deref(),
            saved.cli_tool.as_deref().unwrap_or_default(),
            None,
        );
        let cli_tool = saved
            .cli_tool
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                startup_cmd
                    .as_deref()
                    .and_then(|cmd| cmd.split_whitespace().next())
                    .and_then(cm_core::presets::find_preset)
                    .filter(|preset| !preset.id.is_empty())
                    .map(|preset| preset.id.to_owned())
            })
            .unwrap_or_default();
        let mut spec =
            build_shell_launch(shell, Some(&cwd), startup_cmd.as_deref(), &HashMap::new())?;
        let history_mode = self.shell_history_mode(None);
        apply_shell_history_isolation(&mut spec, shell, &history_mode);
        Ok(OpenEmbeddedTerminal {
            project_id: String::new(),
            title: if saved.title.trim().is_empty() { "Shell".into() } else { saved.title.clone() },
            cli_tool,
            spec,
            herdr_address: None,
            shell_only: true,
            startup_cmd,
        })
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
        let (_, pane) = self.workspace.create_new_workspace_group();
        self.open_embedded_with_id_in_pane(tab, request, pane, true, cx);
    }

    fn open_embedded_with_id_in_pane(
        &mut self,
        tab: TabId,
        mut request: OpenEmbeddedTerminal,
        pane: PaneId,
        activate: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(group_index) = self.workspace.find_pane_group(pane) else {
            self.fail_restored_tab(tab, "目标分屏已关闭".into(), cx);
            return;
        };
        if activate {
            self.workspace.active_workspace = group_index;
        }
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
        let click_move_cursor = settings.click_move_cursor.clone();
        let clipboard_dir = self.state.paths.clipboard_dir();
        let target_pane = pane;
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
                click_move_cursor,
                clipboard_dir,
                init_cols,
                init_rows,
                cx,
            )
        });
        let subscription = cx.subscribe(&view, move |this, _, event, cx| match event {
            TerminalEvent::Changed => {
                this.sync_running(cx);
                let should_probe = this.workspace.tabs.get(&tab).is_some_and(|entry| {
                    let v = entry.view.read(cx);
                    v.request.shell_only
                        && v.detected_session_id.is_none()
                        && matches!(v.agent.status, AgentStatus::Done | AgentStatus::Idle)
                });
                if should_probe {
                    this.probe_split_pane_session_async(tab, cx);
                }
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
                if let Some(index) = this.workspace.find_tab_group(tab) {
                    this.workspace.active_workspace = index;
                    let _ = this.workspace.workspaces[index].layout.activate_tab(tab);
                }
                this.sync_active_tab_flags(cx);
                if let Some(entry) = this.workspace.tabs.get(&tab) {
                    let id = &entry.view.read(cx).request.project_id;
                    if !id.is_empty() {
                        this.state.selected = Some(id.clone());
                    }
                }
                this.save_workspace_session(cx);
                cx.notify();
            }
            TerminalEvent::Copied => {
                this.message(Ok("已复制到剪贴板".into()), cx);
            }
            TerminalEvent::Zoom(delta) => this.zoom_terminal(Some(f32::from(*delta)), cx),
            TerminalEvent::FindText(query) => {
                this.focus_terminal_tab(tab, cx);
                this.workspace.focus_pending = false;
                this.workspace.find_pending_text = Some(query.clone());
                this.workspace.find_pending = true;
                this.apply_terminal_find(query, cx);
            }
            TerminalEvent::BroadcastBytes(bytes) => {
                for target in this.workspace.broadcast_targets(tab) {
                    if let Some(entry) = this.workspace.tabs.get(&target) {
                        entry.view.update(cx, |view, cx| view.write_broadcast_bytes(bytes, cx));
                    }
                }
            }
            TerminalEvent::BroadcastText(text) => {
                for target in this.workspace.broadcast_targets(tab) {
                    if let Some(entry) = this.workspace.tabs.get(&target) {
                        entry.view.update(cx, |view, cx| view.write_broadcast_text(text, cx));
                    }
                }
            }
            TerminalEvent::LinkOpened(msg) => {
                this.message(Ok(msg.clone()), cx);
            }
            TerminalEvent::PreviewFile { path, session_seq } => {
                let gallery = session_seq
                    .and_then(|_| this.workspace.tabs.get(&tab))
                    .map(|entry| {
                        entry
                            .view
                            .read(cx)
                            .added_files
                            .iter()
                            .map(|item| (Some(item.seq), item.path.clone()))
                            .collect()
                    })
                    .unwrap_or_default();
                this.open_inline_file_preview(path.clone(), *session_seq, gallery, cx);
            }
            TerminalEvent::Notice(result) => {
                this.message(result.clone(), cx);
            }
            TerminalEvent::Command(command) => match *command {
                "close" => this.close_terminal(tab, cx),
                "herdr-kill" => this.kill_herdr_tab(tab, cx),
                "restart" => this.restart_terminal(tab, cx),
                "reset-terminal" => this.reset_terminal(tab, cx),
                "broadcast-input" => this.toggle_broadcast_input(cx),
                "external" => this.external_terminal(tab, cx),
                "split-right" => this.split_terminal(SplitAxis::Horizontal, cx),
                "split-down" => this.split_terminal(SplitAxis::Vertical, cx),
                "timeline" => {
                    this.toggle_timeline_drawer(cx);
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
        let layout = &mut self.workspace.workspaces[group_index].layout;
        let previous_active = layout.root().active_tab(target_pane);
        let previous_focused = layout.focused_pane();
        if layout.root().find_tab(tab).is_none() {
            let _ = layout.open_tab_in_pane(target_pane, tab);
        }
        if activate {
            let _ = layout.focus_pane(target_pane);
        } else if let Some(previous_active) = previous_active {
            let _ = layout.activate_tab(previous_active);
            let _ = layout.focus_pane(previous_focused);
        } else {
            let _ = layout.focus_pane(previous_focused);
        }
        self.workspace.tabs.insert(
            tab,
            TerminalTab {
                view: view.clone(),
                _subscription: subscription,
            },
        );
        self.workspace.pending_restore_tabs.remove(&tab);
        self.sync_active_tab_flags(cx);
        self.sync_running(cx);
        cx.emit(request);
        cx.notify();
        self.workspace.focus_pending |= activate;
        self.save_workspace_session(cx);
        self.finish_workspace_restore(cx);
    }

    fn sync_active_tab_flags(&mut self, cx: &mut Context<Self>) {
        self.workspace.reset_single_pane_broadcast();
        let focused_tab = self.workspace.active();
        let group = self.workspace.current_group();
        let visible_tabs: HashSet<_> = group
            .map(WorkspaceGroup::visible_active_tabs)
            .unwrap_or_default()
            .into_iter()
            .collect();
        let multi_pane = group.is_some_and(|group| group.layout.root().leaf_count() > 1);
        let broadcast_input = group.is_some_and(|group| group.broadcast_input);
        for (&tab_id, entry) in &self.workspace.tabs {
            let active = Some(tab_id) == focused_tab;
            entry.view.update(cx, |view, _| {
                view.is_active_tab = active;
                view.set_broadcast_state(
                    multi_pane && visible_tabs.contains(&tab_id),
                    broadcast_input,
                );
                if active {
                    view.agent.mark_focused();
                }
            });
        }
        if self.workspace.right_drawer == Some(RightDrawerTab::Files) {
            self.sync_file_explorer_root(cx);
        }
    }

    pub fn sync_running(&mut self, cx: &Context<Self>) {
        self.workspace
            .external_ids
            .retain(|id| self.state.project(id).is_some());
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
            shell_only: true,
            startup_cmd: None,
        })
    }

    pub fn init_herdr(&mut self, cx: &mut Context<Self>) {
        if self.workspace.herdr_refreshing {
            return;
        }
        self.workspace.herdr_refreshing = true;
        let worker = cx.background_executor().spawn(async {
            let bin = herdr_bridge::find_herdr_core();
            let (server, terminals) = herdr_bridge::refresh_herdr_snapshot(bin.as_deref());
            (bin, server, terminals)
        });
        cx.spawn(async move |this, cx| {
            let (bin, server, terminals) = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.workspace.herdr_bin = bin;
                this.workspace.herdr_refreshing = false;
                this.workspace.herdr_snapshot_ready = true;
                this.workspace.herdr_server = server;
                this.workspace.herdr_terminals = terminals;
                this.sync_herdr_tab_statuses(cx);
                this.sync_running(cx);
                if std::mem::take(&mut this.workspace.pending_restore)
                    && this.workspace.workspaces.is_empty()
                {
                    this.restore_saved_workspace(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_herdr(&mut self, cx: &mut Context<Self>) {
        if self.workspace.herdr_refreshing {
            return;
        }
        let bin = self.workspace.herdr_bin.clone();
        if bin.is_none() {
            return;
        }
        self.workspace.herdr_refreshing = true;
        let worker = cx
            .background_executor()
            .spawn(async move { herdr_bridge::refresh_herdr_snapshot(bin.as_deref()) });
        cx.spawn(async move |this, cx| {
            let (server, terminals) = worker.await;
            let _ = this.update(cx, |this, cx| {
                let external_ids_before = this.workspace.external_ids.len();
                let changed = this.workspace.herdr_server != server
                    || this.workspace.herdr_terminals != terminals;
                this.workspace.herdr_refreshing = false;
                this.workspace.herdr_snapshot_ready = true;
                this.workspace.herdr_server = server;
                this.workspace.herdr_terminals = terminals;
                let status_changed = this.sync_herdr_tab_statuses(cx);
                this.sync_running(cx);
                let external_ids_changed =
                    this.workspace.external_ids.len() != external_ids_before;
                if std::mem::take(&mut this.workspace.pending_restore)
                    && this.workspace.workspaces.is_empty()
                {
                    this.restore_saved_workspace(cx);
                }
                if changed || status_changed || external_ids_changed {
                    cx.notify();
                }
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

    fn sync_herdr_tab_statuses(&mut self, cx: &mut Context<Self>) -> bool {
        let by_addr: HashMap<&str, (AgentStatus, &str)> = self
            .workspace
            .herdr_terminals
            .iter()
            .map(|t| {
                (
                    t.address.as_str(),
                    (
                        herdr_bridge::map_herdr_status(&t.state, t.status.as_deref()),
                        t.agent.as_str(),
                    ),
                )
            })
            .collect();
        let updates_with_tab: Vec<(TabId, Entity<TerminalView>, AgentStatus, String)> = self
            .workspace
            .tabs
            .iter()
            .filter_map(|(&tab, entry)| {
                let addr = entry.view.read(cx).request.herdr_address.clone()?;
                let (status, agent) = by_addr
                    .get(addr.as_str())
                    .copied()
                    .unwrap_or((AgentStatus::Idle, ""));
                Some((tab, entry.view.clone(), status, agent.to_owned()))
            })
            .collect();
        let mut changed = false;
        let mut save_needed = false;
        let mut probe_tabs = Vec::new();
        for (tab, view, status, agent) in updates_with_tab {
            let mut should_probe = false;
            changed |= view.update(cx, |v, cx| {
                let mut changed = v.sync_herdr_status(status, cx);
                let live_agent = agent.trim();
                let is_cli_agent = !live_agent.is_empty() && cli_icon_for(live_agent) != Icon::CliShell;
                if is_cli_agent {
                    if v.request.cli_tool.trim() != live_agent {
                        let prev_preset = cm_core::presets::find_preset(&v.request.cli_tool)
                            .filter(|p| !p.id.is_empty())
                            .map(|p| p.id);
                        let next_preset = cm_core::presets::find_preset(live_agent)
                            .filter(|p| !p.id.is_empty())
                            .map(|p| p.id);
                        if v.request.shell_only && prev_preset.is_some() && prev_preset != next_preset {
                            v.detected_startup_cmd = None;
                            v.detected_session_id = None;
                            v.cli_launched_at = Some(SystemTime::now());
                        }
                        v.request.cli_tool = live_agent.to_owned();
                        changed = true;
                        save_needed = true;
                    }
                    if v.request.shell_only
                        && v.detected_session_id.is_none()
                        && matches!(status, AgentStatus::Done | AgentStatus::Idle)
                    {
                        should_probe = true;
                    }
                } else if !live_agent.is_empty()
                    && v.request.shell_only
                    && !v.request.cli_tool.trim().is_empty()
                    && v.cli_launched_at.is_none_or(|t| {
                        t.elapsed().is_ok_and(|elapsed| elapsed > Duration::from_secs(5))
                    })
                {
                    v.request.cli_tool.clear();
                    v.detected_startup_cmd = None;
                    v.detected_session_id = None;
                    changed = true;
                    save_needed = true;
                }
                changed
            });
            if should_probe {
                probe_tabs.push(tab);
            }
        }
        if save_needed {
            self.save_workspace_session(cx);
        }
        for tab in probe_tabs {
            self.probe_split_pane_session_async(tab, cx);
        }
        changed
    }

    fn ensure_herdr_binary(&mut self, cx: &mut Context<Self>) -> bool {
        if self.workspace.herdr_bin.is_none() {
            self.workspace.herdr_bin = herdr_bridge::find_herdr_core();
        }
        if self.workspace.herdr_bin.is_some() {
            return true;
        }
        self.message(
            Err("未检测到 herdr-core，请先安装或将其加入系统 PATH".into()),
            cx,
        );
        false
    }

    pub fn launch_in_herdr(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(tab) = self.running_project_tab(id, cx) {
            self.focus_terminal_tab(tab, cx);
            return;
        }
        let Some(project) = self.state.project(id).cloned() else {
            return;
        };
        let request = match self.project_terminal_request(&project) {
            Ok(request) => request,
            Err(error) => {
                self.message(Err(error), cx);
                return;
            }
        };
        if !self.ensure_herdr_binary(cx) {
            return;
        }
        let (_, pane) = self.workspace.create_new_workspace_group();
        let tab = TabId(self.workspace.id());
        self.spawn_herdr_in_pane(request, pane, tab, true, cx);
    }

    fn spawn_herdr_in_pane(
        &mut self,
        mut request: OpenEmbeddedTerminal,
        pane: PaneId,
        tab: TabId,
        activate: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(bin) = self.workspace.herdr_bin.clone() else {
            self.fail_restored_tab(tab, "未检测到 herdr-core".into(), cx);
            return;
        };
        let Some(group_index) = self.workspace.find_pane_group(pane) else {
            self.fail_restored_tab(tab, "目标分屏已关闭".into(), cx);
            return;
        };
        let group = &mut self.workspace.workspaces[group_index];
        if group.layout.root().find_tab(tab).is_none() {
            let _ = group.layout.open_tab_in_pane(pane, tab);
        }
        if activate {
            let _ = group.layout.focus_pane(pane);
        }
        self.workspace
            .pending_restore_tabs
            .entry(tab)
            .or_insert_with(|| SavedTab {
                project_id: (!request.project_id.is_empty()).then(|| request.project_id.clone()),
                cwd: request
                    .spec
                    .cwd
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned()),
                title: request.title.clone(),
                shell_only: request.shell_only || request.project_id.is_empty(),
                herdr_address: request.herdr_address.clone(),
                cli_tool: (!request.cli_tool.trim().is_empty())
                    .then(|| request.cli_tool.clone()),
                startup_cmd: request.startup_cmd.clone(),
            });
        self.sync_active_tab_flags(cx);
        if activate {
            self.restore_terminal_focus(cx);
        }
        self.save_workspace_session(cx);
        self.message(
            Ok(format!("正在通过 Herdr Core 启动「{}」…", request.title)),
            cx,
        );

        let worker_bin = bin.clone();
        let worker_spec = request.spec.clone();
        let cwd = request.spec.cwd.clone();
        let label = request.title.clone();
        let worker = cx.background_executor().spawn(async move {
            herdr_bridge::spawn_herdr_terminal(
                &worker_bin,
                worker_spec.cwd.as_deref(),
                &worker_spec,
                Some(&label),
            )
        });
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |this, cx| {
                if !this.workspace.pending_restore_tabs.contains_key(&tab) {
                    if let Ok(address) = result {
                        this.cleanup_orphan_herdr_address(&bin, address, cx);
                    } else {
                        this.refresh_herdr(cx);
                    }
                    return;
                }
                match result {
                    Ok(address) => {
                        let target_pane = this.workspace.find_tab_group(tab).and_then(|index| {
                            this.workspace.workspaces[index].layout.root().find_tab(tab)
                        });
                        let Some(target_pane) = target_pane else {
                            this.fail_restored_tab(tab, "目标分屏已关闭".into(), cx);
                            this.cleanup_orphan_herdr_address(&bin, address, cx);
                            return;
                        };
                        request.spec = herdr_bridge::build_attach_spec(&bin, &address, cwd);
                        request.herdr_address = Some(address.clone());
                        let activate = activate && this.workspace.active() == Some(tab);
                        this.open_embedded_with_id_in_pane(tab, request, target_pane, activate, cx);
                        if activate {
                            this.message(Ok(format!("已启动 Herdr 编排会话 ({address})")), cx);
                        }
                        this.refresh_herdr(cx);
                    }
                    Err(error) => this.fail_restored_tab(tab, error, cx),
                }
            });
        })
        .detach();
    }

    fn cleanup_orphan_herdr_address(
        &mut self,
        bin: &Path,
        address: String,
        cx: &mut Context<Self>,
    ) {
        let bin = bin.to_path_buf();
        let worker = cx
            .background_executor()
            .spawn(async move { herdr_bridge::kill_herdr_terminal(&bin, &address) });
        cx.spawn(async move |this, cx| {
            let _ = worker.await;
            let _ = this.update(cx, |this, cx| this.refresh_herdr(cx));
        })
        .detach();
    }

    fn launch_in_herdr_for_restore(
        &mut self,
        id: &str,
        pane: PaneId,
        tab: TabId,
        cx: &mut Context<Self>,
    ) {
        let request = self
            .state
            .project(id)
            .cloned()
            .ok_or_else(|| "项目已删除".to_owned())
            .and_then(|project| self.project_terminal_request(&project));
        match request {
            Ok(request) if self.ensure_herdr_binary(cx) => {
                self.spawn_herdr_in_pane(request, pane, tab, false, cx);
            }
            Ok(_) => self.fail_restored_tab(tab, "未检测到 herdr-core".into(), cx),
            Err(error) => self.fail_restored_tab(tab, error, cx),
        }
    }

    fn launch_herdr_shell_for_restore(
        &mut self,
        saved: &SavedTab,
        pane: PaneId,
        tab: TabId,
        cx: &mut Context<Self>,
    ) {
        match self.saved_shell_request(saved) {
            Ok(request) if self.ensure_herdr_binary(cx) => {
                self.spawn_herdr_in_pane(request, pane, tab, false, cx);
            }
            Ok(request) => self.open_embedded_with_id_in_pane(tab, request, pane, false, cx),
            Err(error) => self.fail_restored_tab(tab, error, cx),
        }
    }

    fn herdr_attach_request(
        &self,
        info: &HerdrTerminalInfo,
        cx: &Context<Self>,
    ) -> Option<OpenEmbeddedTerminal> {
        let bin = self.workspace.herdr_bin.as_ref()?;
        let cwd = info.cwd.as_ref().map(PathBuf::from);
        let short_agent = herdr_bridge::short_agent_label(&info.agent);
        let project_specs: Vec<(String, String)> = self
            .state
            .projects
            .iter()
            .map(|project| (self.state.path(project), project.name.clone()))
            .collect();
        let group_specs: Vec<(String, String)> = self
            .state
            .groups
            .iter()
            .map(|group| (group.bound_path.clone(), group.name.clone()))
            .collect();
        let (_, resolved_title, _) = herdr_bridge::resolve_project_group_label(
            info.cwd.as_deref(),
            Some(short_agent.as_str()).filter(|label| !label.is_empty()),
            &project_specs,
            &group_specs,
        );
        let title = if info
            .cwd
            .as_deref()
            .is_some_and(|cwd| !cwd.trim().is_empty())
            && !resolved_title.trim().is_empty()
        {
            resolved_title
        } else if !short_agent.is_empty() {
            short_agent
        } else {
            info.address.clone()
        };
        let project_id = info.cwd.as_deref().and_then(|cwd| {
            let cwd = herdr_bridge::normalize_path_key(cwd);
            let mut matching = self
                .state
                .projects
                .iter()
                .filter(|project| {
                    herdr_bridge::normalize_path_key(&self.state.path(project)) == cwd
                        && herdr_agent_matches_project(&info.agent, &project.cli_tool)
                })
                .map(|project| project.id.as_str());
            let project_id = matching.next()?;
            let unique = matching.next().is_none();
            let already_open = self
                .workspace
                .tabs
                .values()
                .any(|entry| entry.view.read(cx).request.project_id == project_id);
            (unique && !already_open).then(|| project_id.to_owned())
        });
        let shell_only = project_id.is_none();
        Some(OpenEmbeddedTerminal {
            project_id: project_id.unwrap_or_default(),
            title,
            cli_tool: info.agent.clone(),
            spec: herdr_bridge::build_attach_spec(bin, &info.address, cwd),
            herdr_address: Some(info.address.clone()),
            shell_only,
            startup_cmd: None,
        })
    }

    pub fn attach_herdr_terminal(
        &mut self,
        info: HerdrTerminalInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let existing = self.workspace.tabs.iter().find_map(|(&tab, entry)| {
            (entry.view.read(cx).request.herdr_address.as_deref() == Some(info.address.as_str()))
                .then_some(tab)
        });
        if let Some(tab) = existing {
            self.activate_terminal(tab, window, cx);
            return;
        }
        if !self.ensure_herdr_binary(cx) {
            return;
        }
        if let Some(request) = self.herdr_attach_request(&info, cx) {
            self.open_embedded(request, cx);
            self.message(Ok(format!("已接入 Herdr 会话 ({})", info.address)), cx);
        }
    }

    pub fn attach_herdr_terminal_in_split(
        &mut self,
        info: HerdrTerminalInfo,
        axis: SplitAxis,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let existing = self.workspace.tabs.iter().find_map(|(&tab, entry)| {
            (entry.view.read(cx).request.herdr_address.as_deref() == Some(info.address.as_str()))
                .then_some(tab)
        });
        if let Some(tab) = existing {
            let index = self.workspace.ensure_active_group();
            let target_pane = self.workspace.workspaces[index].layout.focused_pane();
            let edge = if axis == SplitAxis::Horizontal {
                DropEdge::Right
            } else {
                DropEdge::Bottom
            };
            self.split_existing_tab(tab, target_pane, edge, cx);
            self.activate_terminal(tab, window, cx);
            return;
        }
        if !self.ensure_herdr_binary(cx) {
            return;
        }
        let Some(request) = self.herdr_attach_request(&info, cx) else {
            return;
        };
        let Some(pane) = self.workspace.split_active_pane(axis) else {
            return;
        };
        let tab = TabId(self.workspace.id());
        self.open_embedded_with_id_in_pane(tab, request, pane, true, cx);
        self.message(Ok(format!("已接入 Herdr 会话 ({})", info.address)), cx);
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
        let folder_tint = default_folder_color(t.is_dark);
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
                .child(crate::i18n::tr("接入到标签页"))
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
                    .child(crate::i18n::tr("在右侧分屏中接入"))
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
                    .child(icon(Icon::FolderSearch, 13.5, folder_tint))
                    .child(crate::i18n::tr("在资源管理器中打开"))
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
                        .child(crate::i18n::tr("终止 Herdr 进程 (hc kill)"))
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

    pub fn render_herdr_group_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let position = self.workspace.herdr_group_menu?;
        let mode = HerdrGroupMode::from_setting(&self.state.settings.herdr_group_mode);
        let t = self.t();
        let teal = t.teal;
        let mut entries = div()
            .id("herdr-group-mode-menu")
            .w(px(164.))
            .p(px(5.))
            .rounded(px(10.))
            .bg(t.surface)
            .border_1()
            .border_color(t.border_strong)
            .shadow_lg()
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.workspace.herdr_group_menu = None;
                cx.notify();
            }));

        for (target, id, mark, label) in [
            (
                HerdrGroupMode::Project,
                "herdr-group-option-project",
                Icon::Folder,
                "按项目分类",
            ),
            (
                HerdrGroupMode::Agent,
                "herdr-group-option-agent",
                Icon::Cpu,
                "按智能体分类",
            ),
        ] {
            let selected = target == mode;
            entries = entries.child(
                button(id, "", ButtonStyle::Ghost, t)
                    .w_full()
                    .h(px(30.))
                    .px(px(8.))
                    .rounded(px(7.))
                    .justify_between()
                    .text_color(if selected { t.text } else { t.text_secondary })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(icon(mark, 13., teal))
                            .child(crate::i18n::tr(label)),
                    )
                    .when(selected, |row| {
                        row.child(icon(Icon::Check, 12.5, t.green))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.settings.herdr_group_mode = target.as_setting().into();
                        let _ = this.state.settings.save(this.state.paths.settings_path());
                        this.workspace.herdr_group_menu = None;
                        cx.notify();
                    })),
            );
        }

        Some(
            deferred(
                anchored()
                    .position(position)
                    .snap_to_window()
                    .child(entries),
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

    fn release_terminal_tab(&mut self, tab: TabId, cx: &mut Context<Self>) {
        self.workspace.pending_restore_tabs.remove(&tab);
        if let Some(entry) = self.workspace.tabs.remove(&tab) {
            entry.view.update(cx, |view, cx| view.shutdown(cx));
        }
        if self.workspace.subagent_drawer_tab == Some(tab) {
            self.workspace.subagent_drawer_tab = None;
        }
        let history_belongs_here = match &self.workspace.history_timeline {
            HistoryTimelineState::Loading { tab: current }
            | HistoryTimelineState::Loaded { tab: current, .. }
            | HistoryTimelineState::Error { tab: current, .. } => *current == tab,
            HistoryTimelineState::Idle => false,
        };
        if history_belongs_here {
            self.workspace.history_timeline = HistoryTimelineState::Idle;
        }
        if self.workspace.tab_menu.is_some_and(|menu| menu.tab == tab) {
            self.workspace.tab_menu = None;
        }
    }

    fn workspace_layout_changed(&mut self, cx: &mut Context<Self>) {
        self.workspace.pane_menu = None;
        self.workspace.tab_drop = None;
        self.workspace.dragging = None;
        self.workspace.prune_stale_layout_bounds();
        self.sync_active_tab_flags(cx);
        self.sync_running(cx);
        self.restore_terminal_focus(cx);
        self.save_workspace_session(cx);
        self.finish_workspace_restore(cx);
        cx.notify();
    }

    pub fn close_terminal(&mut self, tab: TabId, cx: &mut Context<Self>) {
        self.workspace.close_confirm = None;
        self.workspace.close_layout_tab(tab);
        self.release_terminal_tab(tab, cx);
        self.workspace_layout_changed(cx);
    }

    pub fn close_workspace_group(&mut self, group_index: usize, cx: &mut Context<Self>) {
        self.workspace.close_confirm = None;
        let Some(group) = self.workspace.remove_workspace_group(group_index) else {
            return;
        };
        let mut tabs = Vec::new();
        collect_pane_tabs(group.layout.root(), &mut tabs);
        for tab in tabs {
            self.release_terminal_tab(tab, cx);
        }
        self.workspace_layout_changed(cx);
    }

    fn restart_terminal(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let Some(entry) = self.workspace.tabs.get(&tab) else {
            return;
        };
        let request = entry.view.read(cx).request.clone();
        let Some(group_index) = self.workspace.find_tab_group(tab) else {
            return;
        };
        let Some(pane) = self.workspace.workspaces[group_index]
            .layout
            .root()
            .find_tab(tab)
        else {
            return;
        };
        entry.view.update(cx, |view, cx| view.shutdown(cx));
        self.open_embedded_with_id_in_pane(tab, request, pane, true, cx);
    }

    fn reset_terminal(&mut self, tab: TabId, cx: &mut Context<Self>) {
        if let Some(entry) = self.workspace.tabs.get(&tab) {
            entry.view.update(cx, |view, cx| view.reset_terminal(cx));
        }
        self.restore_terminal_focus(cx);
    }

    fn export_terminal_log(&mut self, tab: TabId, cx: &mut Context<Self>) {
        if let Some(entry) = self.workspace.tabs.get(&tab) {
            entry.view.update(cx, |view, cx| view.export_log(cx));
        }
    }

    pub(crate) fn toggle_broadcast_input(&mut self, cx: &mut Context<Self>) {
        let Some(group) = self.workspace.current_group_mut() else {
            return;
        };
        if group.layout.root().leaf_count() <= 1 {
            group.broadcast_input = false;
            return;
        }
        group.broadcast_input = !group.broadcast_input;
        let enabled = group.broadcast_input;
        self.sync_active_tab_flags(cx);
        self.message(
            Ok(crate::i18n::tr(if enabled {
                "已开启多窗格同步输入"
            } else {
                "已关闭多窗格同步输入"
            }).into()),
            cx,
        );
        cx.notify();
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

    pub(crate) fn visible_terminal_tabs(&self) -> Vec<TabId> {
        let Some(group) = self.workspace.current_group() else {
            return Vec::new();
        };
        group
            .visible_active_tabs()
            .into_iter()
            .filter(|tab| self.workspace.tabs.contains_key(tab))
            .collect()
    }

    pub(crate) fn paste_text_into_active_terminal(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let entry = self.workspace.active().and_then(|tab| self.workspace.tabs.get(&tab));
        let Some(entry) = entry else {
            self.message(Err("没有可用的终端".into()), cx);
            return false;
        };
        if !entry.view.read(cx).running() {
            self.message(Err("当前终端已退出".into()), cx);
            return false;
        }
        entry.view.update(cx, |view, cx| view.paste_raw_text(text, cx))
    }

    pub(crate) fn paste_text_into_visible_panes(&mut self, text: &str, cx: &mut Context<Self>) -> usize {
        let mut count = 0;
        for tab in self.visible_terminal_tabs() {
            if let Some(entry) = self.workspace.tabs.get(&tab) {
                if entry.view.read(cx).running()
                    && entry.view.update(cx, |view, cx| view.paste_raw_text_without_broadcast(text, cx))
                {
                    count += 1;
                }
            }
        }
        count
    }

    pub(crate) fn insert_path_into_active_terminal(
        &mut self,
        path: &Path,
        image_attachment: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tab) = self.workspace.active() else {
            self.message(Err("没有可用的终端".into()), cx);
            return false;
        };
        let Some(entry) = self.workspace.tabs.get(&tab) else {
            return false;
        };
        let path = path.to_path_buf();
        let inserted = entry
            .view
            .update(cx, |view, cx| view.insert_path(&path, image_attachment, cx));
        if inserted {
            self.message(Ok("已插入路径到当前终端".into()), cx);
            true
        } else {
            false
        }
    }

    fn activate_terminal(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group_index) = self.workspace.find_tab_group(tab) else {
            return;
        };
        self.workspace.tab_menu = None;
        self.workspace.pane_menu = None;
        self.workspace.tab_drop = None;
        self.workspace.active_workspace = group_index;
        let _ = self.workspace.workspaces[group_index]
            .layout
            .activate_tab(tab);
        let focused = self.workspace.workspaces[group_index].layout.focused_pane();
        if self.workspace.workspaces[group_index]
            .maximized
            .is_some_and(|p| p != focused)
        {
            self.workspace.workspaces[group_index].maximized = None;
        }
        self.sync_active_tab_flags(cx);
        if self.workspace.find_open
            && let Some(input) = self.workspace.find_input.clone()
        {
            let query = input.read(cx).value().to_string();
            if !query.is_empty() {
                self.apply_terminal_find(&query, cx);
            }
        }
        if let Some(entry) = self.workspace.tabs.get(&tab) {
            window.focus(&entry.view.read(cx).focus);
            let id = &entry.view.read(cx).request.project_id;
            if !id.is_empty() {
                self.state.selected = Some(id.clone());
            }
        } else {
            window.focus(&self.focus);
        }
        self.save_workspace_session(cx);
        cx.notify();
    }

    pub(crate) fn focus_terminal_tab(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let Some(group_index) = self.workspace.find_tab_group(tab) else {
            return;
        };
        self.workspace.tab_menu = None;
        self.workspace.pane_menu = None;
        self.workspace.tab_drop = None;
        self.workspace.active_workspace = group_index;
        let group = &mut self.workspace.workspaces[group_index];
        let _ = group.layout.activate_tab(tab);
        group.maximized = None;
        if let Some(entry) = self.workspace.tabs.get(&tab) {
            let project_id = entry.view.read(cx).request.project_id.clone();
            if !project_id.is_empty() {
                self.state.selected = Some(project_id);
            }
        }
        self.sync_active_tab_flags(cx);
        self.restore_terminal_focus(cx);
        self.save_workspace_session(cx);
    }

    fn switch_workspace(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.workspace.workspaces.len() {
            return;
        }
        self.workspace.active_workspace = index;
        self.workspace.close_confirm = None;
        self.workspace.tab_menu = None;
        self.workspace.pane_menu = None;
        self.workspace.tab_drop = None;
        self.workspace.dragging = None;
        let tab = self.workspace.active();
        self.sync_active_tab_flags(cx);
        if self.workspace.find_open
            && let Some(input) = self.workspace.find_input.clone()
        {
            let query = input.read(cx).value().to_string();
            if !query.is_empty() {
                self.apply_terminal_find(&query, cx);
            }
        }
        if let Some(tab) = tab
            && let Some(entry) = self.workspace.tabs.get(&tab)
        {
            window.focus(&entry.view.read(cx).focus);
            let project_id = entry.view.read(cx).request.project_id.clone();
            if !project_id.is_empty() {
                self.state.selected = Some(project_id);
            }
        } else {
            window.focus(&self.focus);
        }
        self.save_workspace_session(cx);
        cx.notify();
    }

    pub fn refresh_process_memory(&mut self, cx: &mut Context<Self>) {
        let next = current_process_memory_bytes();
        let prev_label = self.workspace.process_memory_bytes.map(format_memory_label);
        let next_label = next.map(format_memory_label);
        self.workspace.process_memory_bytes = next;
        if prev_label != next_label {
            cx.notify();
        }
    }

    fn toggle_timeline_drawer(&mut self, cx: &mut Context<Self>) {
        self.toggle_right_drawer(RightDrawerTab::Timeline, cx);
    }

    fn toggle_files_drawer(&mut self, cx: &mut Context<Self>) {
        self.toggle_right_drawer(RightDrawerTab::Files, cx);
    }

    fn toggle_right_drawer(&mut self, tab: RightDrawerTab, cx: &mut Context<Self>) {
        if self.workspace.active().is_none() {
            return;
        }
        let next = (self.workspace.right_drawer != Some(tab)).then_some(tab);
        self.set_right_drawer(next, cx);
    }

    pub(crate) fn sync_file_explorer_root(&mut self, cx: &mut Context<Self>) {
        let (cwd, linked_roots) = self
            .workspace
            .active()
            .and_then(|active| self.workspace.tabs.get(&active))
            .map(|entry| {
                let req = &entry.view.read(cx).request;
                let linked = self
                    .state
                    .project(&req.project_id)
                    .map(|p| {
                        p.linked_dirs
                            .iter()
                            .filter(|s| !s.trim().is_empty())
                            .map(PathBuf::from)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                (req.spec.cwd.clone(), linked)
            })
            .unwrap_or((None, Vec::new()));
        let roots_changed = self.workspace.file_explorer.set_linked_roots(linked_roots);
        let root_changed = self.workspace.file_explorer.set_root(cwd);
        if root_changed {
            self.workspace.file_tree_scroll = gpui::ScrollHandle::new();
        }
        if roots_changed || root_changed {
            self.request_file_explorer_scan(cx);
        }
        // Pasted session images remain useful while chatting in another project.
        let clipboard_dir = self.state.paths.clipboard_dir();
        if !self
            .workspace
            .inline_preview
            .as_ref()
            .is_some_and(|preview| preview.path.starts_with(&clipboard_dir))
        {
            self.workspace.inline_preview = None;
        }
    }

    fn request_file_explorer_scan(&mut self, cx: &mut Context<Self>) {
        let scan = self.workspace.file_explorer.refresh();
        let worker = cx.background_executor().spawn(async move { scan.run() });
        cx.spawn(async move |this, cx| {
            let (generation, entries, last_error) = worker.await;
            let _ = this.update(cx, |this, cx| {
                if this.workspace.file_explorer.apply_scan_result(generation, entries, last_error) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn set_right_drawer(&mut self, next: Option<RightDrawerTab>, cx: &mut Context<Self>) {
        self.workspace.right_drawer = next;
        if next.is_none() {
            self.workspace.history_timeline = HistoryTimelineState::Idle;
            self.workspace.file_explorer.clear();
            self.workspace.inline_preview = None;
            self.workspace.file_tree_scroll = gpui::ScrollHandle::new();
        } else if next == Some(RightDrawerTab::Files) {
            self.sync_file_explorer_root(cx);
        }
        cx.notify();
    }

    fn load_active_history_timeline(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let Some(entry) = self.workspace.tabs.get(&tab) else {
            return;
        };
        let (cwd, cli_tool, mut startup_args, project_id) = {
            let v = entry.view.read(cx);
            (
                v.request.spec.cwd.clone(),
                v.request.cli_tool.clone(),
                v.request.spec.args.clone(),
                v.request.project_id.clone(),
            )
        };
        if !project_id.is_empty() {
            if let Some(project) = self.state.projects.iter().find(|p| p.id == project_id) {
                if !project.cli_args.trim().is_empty() {
                    startup_args.push(project.cli_args.clone());
                }
                if !project.startup_cmd.trim().is_empty() {
                    startup_args.push(project.startup_cmd.clone());
                }
            }
        }
        self.workspace.history_timeline = HistoryTimelineState::Loading { tab };
        cx.notify();
        let worker = cx
            .background_executor()
            .spawn(async move { load_recent_history(cwd.as_deref(), &cli_tool, &startup_args, 30) });
        cx.spawn(async move |this, cx| {
            let outcome = worker.await;
            let _ = this.update(cx, |this, cx| {
                if this.workspace.right_drawer != Some(RightDrawerTab::Timeline) {
                    this.workspace.history_timeline = HistoryTimelineState::Idle;
                    return;
                }
                let still_waiting = matches!(
                    this.workspace.history_timeline,
                    HistoryTimelineState::Loading { tab: cur } if cur == tab
                );
                if !still_waiting {
                    return;
                }
                this.workspace.history_timeline = match outcome {
                    Ok(result) => HistoryTimelineState::Loaded {
                        tab,
                        result,
                        expanded: None,
                    },
                    Err(message) => HistoryTimelineState::Error { tab, message },
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub fn focus_project_terminal(
        &mut self,
        project: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.running_project_tab(project, cx) {
            self.activate_terminal(tab, window, cx);
        }
    }

    pub(crate) fn launch_project_in_split(&mut self, project_id: &str, cx: &mut Context<Self>) {
        if let Some(tab) = self.running_project_tab(project_id, cx) {
            if let Some(group) = self.workspace.current_group() {
                let pane = group.layout.focused_pane();
                self.split_existing_tab(tab, pane, DropEdge::Right, cx);
            }
            return;
        }
        let Some(project) = self.state.project(project_id).cloned() else {
            return;
        };
        let request = match self.project_terminal_request(&project) {
            Ok(request) => request,
            Err(error) => {
                self.message(Err(error), cx);
                return;
            }
        };
        let active_is_herdr = self
            .workspace
            .active()
            .and_then(|tab| self.workspace.tabs.get(&tab))
            .is_some_and(|entry| entry.view.read(cx).request.herdr_address.is_some());
        let use_herdr = project.use_herdr || (active_is_herdr && self.workspace.herdr_bin.is_some());
        if use_herdr && !self.ensure_herdr_binary(cx) {
            return;
        }
        let Some(pane) = self.workspace.split_active_pane(SplitAxis::Horizontal) else {
            return;
        };
        let tab = TabId(self.workspace.id());
        if use_herdr {
            self.spawn_herdr_in_pane(request, pane, tab, true, cx);
        } else {
            self.open_embedded_with_id_in_pane(tab, request, pane, true, cx);
        }
    }

    fn split_existing_tab(
        &mut self,
        tab: TabId,
        target_pane: PaneId,
        edge: DropEdge,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.move_tab_to_edge(tab, target_pane, edge) {
            self.workspace.tab_menu = None;
            self.workspace.pane_menu = None;
            self.sync_active_tab_flags(cx);
            self.restore_terminal_focus(cx);
            self.save_workspace_session(cx);
            cx.notify();
        }
    }

    fn merge_workspace_group_into_pane(
        &mut self,
        source_id: WorkspaceGroupId,
        target_pane: PaneId,
        edge: DropEdge,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self
            .workspace
            .workspaces
            .iter()
            .find(|group| group.id == source_id)
        else {
            return;
        };
        if source.layout.root().tab_count() != 1 || source.layout.root().contains_pane(target_pane)
        {
            return;
        }
        let mut tabs = Vec::new();
        collect_pane_tabs(source.layout.root(), &mut tabs);
        if let Some(tab) = tabs.first() {
            self.split_existing_tab(*tab, target_pane, edge, cx);
        }
    }

    fn merge_pane_into_neighbor(&mut self, pane: PaneId, cx: &mut Context<Self>) {
        let Some(group_index) = self.workspace.find_pane_group(pane) else {
            return;
        };
        self.workspace.active_workspace = group_index;
        if let Ok(Some(_)) = self.workspace.workspaces[group_index]
            .layout
            .unsplit_pane_merge(pane)
        {
            self.workspace.workspaces[group_index].maximized = None;
            self.workspace.pane_menu = None;
            self.sync_active_tab_flags(cx);
            self.restore_terminal_focus(cx);
            self.save_workspace_session(cx);
            cx.notify();
        }
    }

    fn detach_pane_to_tab(&mut self, pane: PaneId, cx: &mut Context<Self>) {
        if self.workspace.detach_pane_to_new_workspace(pane).is_some() {
            self.workspace.pane_menu = None;
            self.workspace.tab_menu = None;
            self.sync_active_tab_flags(cx);
            self.restore_terminal_focus(cx);
            self.save_workspace_session(cx);
            self.message(Ok("已将此分屏还原为独立标签".into()), cx);
            cx.notify();
        }
    }

    fn unsplit_active_workspace_to_tabs(&mut self, cx: &mut Context<Self>) {
        let idx = self.workspace.active_workspace;
        let count = self.workspace.unsplit_workspace_to_tabs(idx);
        if count > 0 {
            self.workspace.pane_menu = None;
            self.workspace.tab_menu = None;
            self.sync_active_tab_flags(cx);
            self.restore_terminal_focus(cx);
            self.save_workspace_session(cx);
            self.message(Ok(format!("已将 {count} 个分屏全部还原为独立标签")), cx);
            cx.notify();
        }
    }

    fn split_herdr_terminal(&mut self, axis: SplitAxis, cx: &mut Context<Self>) {
        if !self.ensure_herdr_binary(cx) {
            return;
        }
        let active = self
            .workspace
            .active()
            .and_then(|tab| self.workspace.tabs.get(&tab))
            .map(|entry| entry.view.read(cx).request.clone());
        let shell = if self.state.settings.default_shell.is_empty() {
            "powershell"
        } else {
            &self.state.settings.default_shell
        };
        let (project_id, title, cwd, env) = match active {
            Some(active) => (
                active.project_id,
                active.title,
                active.spec.cwd,
                active.spec.env,
            ),
            None => (
                String::new(),
                "Shell".into(),
                Some(self.default_terminal_cwd()),
                HashMap::new(),
            ),
        };
        let mut spec = match build_shell_launch(shell, cwd.as_deref(), None, &env) {
            Ok(spec) => spec,
            Err(error) => {
                self.message(Err(error), cx);
                return;
            }
        };
        let history_mode =
            self.shell_history_mode((!project_id.is_empty()).then_some(project_id.as_str()));
        apply_shell_history_isolation(&mut spec, shell, &history_mode);
        let Some(pane) = self.workspace.split_active_pane(axis) else {
            return;
        };
        let tab = TabId(self.workspace.id());
        self.spawn_herdr_in_pane(
            OpenEmbeddedTerminal {
                project_id: String::new(),
                title,
                cli_tool: String::new(),
                spec,
                herdr_address: None,
                shell_only: true,
                startup_cmd: None,
            },
            pane,
            tab,
            true,
            cx,
        );
    }

    pub(crate) fn split_terminal(&mut self, axis: SplitAxis, cx: &mut Context<Self>) {
        if self.workspace.active().is_none() {
            self.new_terminal(cx);
            if self.workspace.active().is_none() {
                return;
            }
        }
        let active_request = self
            .workspace
            .active()
            .and_then(|id| self.workspace.tabs.get(&id))
            .map(|entry| entry.view.read(cx).request.clone());
        if active_request
            .as_ref()
            .is_some_and(|active| active.herdr_address.is_some())
            && self.workspace.herdr_bin.as_ref().is_some()
        {
            self.split_herdr_terminal(axis, cx);
            return;
        }
        let group_index = self.workspace.ensure_active_group();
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
                        project_id: String::new(),
                        title: if active.title.trim().is_empty() {
                            "Shell".into()
                        } else {
                            active.title
                        },
                        cli_tool: String::new(),
                        spec,
                        herdr_address: None,
                        shell_only: true,
                        startup_cmd: None,
                    }
                })
            }
            None => self.default_request(),
        };
        match request {
            Ok(request) => {
                if self.workspace.workspaces[group_index]
                    .layout
                    .split_pane(axis, split, pane)
                    .is_ok()
                {
                    let _ = self.workspace.workspaces[group_index]
                        .layout
                        .focus_pane(pane);
                    self.workspace.workspaces[group_index].maximized = None;
                    let tab = TabId(self.workspace.id());
                    self.open_embedded_with_id_in_pane(tab, request, pane, true, cx);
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
                let _ = self
                    .workspace
                    .layout_mut()
                    .set_split_ratio(drag.split, ratio);
                cx.notify();
            }
        }
    }

    pub(crate) fn notify_visible_terminals(&self, cx: &mut Context<Self>) {
        for tab in self.visible_terminal_tabs() {
            if let Some(entry) = self.workspace.tabs.get(&tab) {
                entry.view.update(cx, |_, cx| cx.notify());
            }
        }
    }

    pub fn finish_workspace_drag(&mut self, cx: &mut Context<Self>) {
        let changed = self.workspace.dragging.is_some();
        self.workspace.dragging = None;
        self.workspace.tab_drop = None;
        if changed {
            self.save_workspace_session(cx);
            self.notify_visible_terminals(cx);
            cx.notify();
        }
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
        if self.modal.is_none() && !self.workspace.workspaces.is_empty() {
            let next = (self.workspace.active_workspace + 1) % self.workspace.workspaces.len();
            self.switch_workspace(next, window, cx);
        }
    }
    pub fn workspace_previous_action(
        &mut self,
        _: &PreviousTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_none() && !self.workspace.workspaces.is_empty() {
            let previous = if self.workspace.active_workspace == 0 {
                self.workspace.workspaces.len() - 1
            } else {
                self.workspace.active_workspace - 1
            };
            self.switch_workspace(previous, window, cx);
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
    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_hidden = !self.sidebar_hidden;
        if !self.workspace.tabs.is_empty() {
            self.save_workspace_session(cx);
        }
        cx.notify();
    }
    pub fn workspace_sidebar_action(
        &mut self,
        _: &ToggleSidebar,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_sidebar(cx);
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
    pub fn workspace_broadcast_action(
        &mut self,
        _: &ToggleBroadcastInput,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal.is_none() {
            self.toggle_broadcast_input(cx);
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
        if action.index < self.workspace.workspaces.len() {
            self.switch_workspace(action.index, window, cx);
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
        let pending_text = self.workspace.find_pending_text.take();
        if let Some(input) = &self.workspace.find_input {
            input.update(cx, |i, cx| {
                i.theme = t;
                if let Some(query) = &pending_text {
                    i.set(query, cx);
                }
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
                active_tab,
                ..
            } => {
                let pane = *pane_id;
                let pane_header_group = gpui::SharedString::from(format!("pane-header-{}", pane.0));
                let focused = self.workspace.layout().focused_pane() == pane;
                let multi_pane = self.workspace.layout().root().leaf_count() > 1;
                let broadcast_input = multi_pane
                    && self.workspace.current_group().is_some_and(|group| group.broadcast_input);
                let active_pane_details = active_tab
                    .and_then(|tab| self.workspace.tabs.get(&tab).map(|entry| (tab, entry)))
                    .map(|(tab, entry)| {
                        let view = entry.view.read(cx);
                        let project = self.state.project(&view.request.project_id);
                        (
                            tab,
                            display_tab_title(
                                project.map(|project| project.name.as_str()),
                                &view.request.title,
                            ),
                            resolve_effective_cli_tool(
                                &view.request.cli_tool,
                                project.map(|project| project.cli_tool.as_str()),
                                view.request.herdr_address.as_deref(),
                                false,
                            ),
                            view.running(),
                            view.agent.status,
                            view.request.herdr_address.clone(),
                        )
                    });
                let menu_open_here = self.workspace.pane_menu.is_some_and(|m| m.pane == pane);
                let btn_size = px(20.);

                let mut tools = div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .flex_shrink_0()
                    .when(multi_pane && !focused && !menu_open_here, |s| {
                        s.opacity(0.5)
                            .group_hover(pane_header_group.clone(), |h| h.opacity(1.0))
                    });
                if multi_pane {
                    tools = tools.child(
                        icon_button(
                            format!("pane-{}-maximize", pane.0),
                            if self.workspace.maximized() == Some(pane) {
                                Icon::Minimize
                            } else {
                                Icon::Maximize
                            },
                            if self.workspace.maximized() == Some(pane) {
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
                            this.workspace.focus_pane_in_owner(pane);
                            let current_maximized = this.workspace.maximized();
                            this.workspace
                                .set_maximized(if current_maximized == Some(pane) {
                                    None
                                } else {
                                    Some(pane)
                                });
                            this.restore_terminal_focus(cx);
                            cx.notify();
                        })),
                    );
                }
                tools = tools.child(
                    icon_button(
                        format!("pane-{}-more", pane.0),
                        Icon::MoreHorizontal,
                        if menu_open_here {
                            ""
                        } else {
                            "更多窗格操作"
                        },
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
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(
                            move |this, event: &gpui::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.workspace.focus_pane_in_owner(pane);
                                if this.workspace.pane_menu.is_some_and(|m| m.pane == pane) {
                                    this.workspace.pane_menu = None;
                                } else {
                                    let pos = event.position;
                                    this.workspace.pane_menu = Some(PaneMenu {
                                        pane,
                                        position: point(
                                            (pos.x - px(244.)).max(px(10.)),
                                            pos.y + px(18.),
                                        ),
                                    });
                                }
                                cx.notify();
                            },
                        ),
                    ),
                );
                if let Some((tab, _, _, _, _, herdr_address)) = &active_pane_details {
                    let close_tab_id = *tab;
                    let is_herdr_pane = herdr_address.is_some();
                    tools = tools.child(
                        icon_button(
                            format!("pane-{}-close", pane.0),
                            Icon::X,
                            if is_herdr_pane {
                                "断开视图"
                            } else {
                                "关闭此窗格"
                            },
                            t,
                        )
                        .w(px(20.))
                        .h(px(20.))
                        .rounded(px(6.))
                        .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                            cx.stop_propagation();
                            if is_herdr_pane {
                                this.close_terminal(close_tab_id, cx);
                            } else {
                                this.workspace.pane_menu = None;
                                this.workspace.tab_menu = None;
                                this.workspace.close_confirm = Some(CloseConfirmPopover {
                                    target: CloseConfirmTarget::Pane(close_tab_id),
                                    position: point(
                                        (event.position().x - px(168.)).max(px(10.)),
                                        event.position().y + px(14.),
                                    ),
                                    pane_count: 1,
                                });
                                cx.notify();
                            }
                        })),
                    );
                }

                let content = active_tab
                    .and_then(|tab| self.workspace.tabs.get(&tab))
                    .map(|entry| entry.view.clone());
                let pending_restore = if content.is_none() {
                    active_tab
                        .and_then(|tab| self.workspace.pending_restore_tabs.get(&tab))
                        .map(|saved| {
                            let title = display_tab_title(
                                saved
                                    .project_id
                                    .as_deref()
                                    .and_then(|id| self.state.project(id))
                                    .map(|project| project.name.as_str()),
                                &saved.title,
                            );
                            (title, saved.herdr_address.clone())
                        })
                } else {
                    None
                };
                if let Some(view) = &content {
                    let family = settings.terminal_font_family.clone();
                    let size = (settings.terminal_font_size + self.workspace.zoom).clamp(8., 40.);
                    let line_height = settings.terminal_line_height;
                    let cursor_style = settings.terminal_cursor_style.clone();
                    let layout_dragging = self.workspace.dragging.is_some()
                        || self.resizing
                        || self.right_resizing;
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
                        view.click_move_cursor = settings.click_move_cursor.clone();
                        view.layout_dragging = layout_dragging;
                        view.is_active_tab = focused;
                        view.set_broadcast_state(multi_pane, broadcast_input);
                    });
                }

                let pane_bounds_map = self.workspace.pane_bounds.clone();
                let active_drop_zone = self
                    .workspace
                    .tab_drop
                    .filter(|(p, _)| *p == pane)
                    .map(|(_, z)| z);
                let target_group_id = self.workspace.current_group().map(|group| group.id);
                let bg_fit = if settings.bg_fit == "contain" {
                    ObjectFit::Contain
                } else {
                    ObjectFit::Cover
                };
                let bg_opacity = settings.bg_opacity.clamp(0.05, 1.0);
                let bg_darken = settings.bg_darken.clamp(0.0, 0.95);

                div()
                    .id(("pane", pane.0))
                    .relative()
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
                    .when(focused && multi_pane, |pane_element| {
                        pane_element.child(
                            div()
                                .absolute()
                                .top_0()
                                .left(px(18.))
                                .right(px(18.))
                                .h(px(1.5))
                                .rounded_full()
                                .bg(t.accent.opacity(0.75)),
                        )
                    })
                    .when(multi_pane, |pane_element| {
                        let header_top = if t.is_dark {
                            t.surface.opacity(0.92)
                        } else {
                            t.surface
                        };
                        let pane_drag_payload = active_pane_details.as_ref().map(|details| {
                            PaneDrag {
                                pane,
                                tab: details.0,
                                title: details.1.clone(),
                                cli_tool: details.2.clone(),
                                theme: t,
                            }
                        });
                        pane_element.child(
                            div()
                                .id(("pane-header", pane.0))
                                .group(pane_header_group)
                                .h(px(28.))
                                .flex_shrink_0()
                                .px(px(8.))
                                .gap(px(6.))
                                .flex()
                                .items_center()
                                .overflow_hidden()
                                .cursor_grab()
                                .when_some(pane_drag_payload, |header, payload| {
                                    header.on_drag(payload, |drag, _, _, cx| cx.new(|_| drag.clone()))
                                })
                                .bg(linear_gradient(
                                    180.,
                                    linear_color_stop(header_top, 0.),
                                    linear_color_stop(t.pane_header, 1.),
                                ))
                                .border_b_1()
                                .border_color(t.border_subtle.opacity(0.85))
                                .child({
                                    let (status, running) = active_pane_details
                                        .as_ref()
                                        .map(|(_, _, _, running, status, _)| (*status, *running))
                                        .unwrap_or((AgentStatus::Idle, false));
                                    let color: Hsla = if status == AgentStatus::Idle {
                                        if running { t.green } else { t.muted }
                                    } else {
                                        rgb(status.color_hex()).into()
                                    };
                                    div()
                                        .w(px(10.))
                                        .h(px(10.))
                                        .rounded_full()
                                        .bg(color.opacity(if running { 0.22 } else { 0. }))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(color))
                                })
                                .when_some(active_pane_details.as_ref(), |header, details| {
                                    header
                                        .child(cli_brand_logo(&details.2, 13., t))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_size(px(11.))
                                                .font_weight(if focused {
                                                    FontWeight::MEDIUM
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(if focused { t.text } else { t.muted })
                                                .child(details.1.clone()),
                                        )
                                        .when_some(details.5.clone(), |header, address| {
                                            let teal = t.teal;
                                            header.child(
                                                div()
                                                    .h(px(15.))
                                                    .px(px(5.))
                                                    .rounded_full()
                                                    .bg(teal.opacity(0.14))
                                                    .border_1()
                                                    .border_color(teal.opacity(0.36))
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .font_family("Cascadia Mono")
                                                    .text_size(px(9.))
                                                    .text_color(teal)
                                                    .child(address),
                                            )
                                        })
                                })
                                .when(broadcast_input, |header| {
                                    let amber = t.amber;
                                    let compact_pill = width < 340.;
                                    header.child(
                                        div()
                                            .id(("pane-broadcast-input", pane.0))
                                            .h(px(17.))
                                            .px(px(if compact_pill { 4. } else { 5. }))
                                            .rounded(px(5.))
                                            .bg(amber.opacity(0.15))
                                            .border_1()
                                            .border_color(amber.opacity(0.45))
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(3.))
                                            .text_size(px(9.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(amber)
                                            .cursor_pointer()
                                            .hover(|style| style.bg(amber.opacity(0.26)))
                                            .tooltip(move |_, cx| {
                                                cx.new(|_| crate::ui::components::Tip("关闭同步输入", t))
                                                    .into()
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|_, _, _, cx| cx.stop_propagation()),
                                            )
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.toggle_broadcast_input(cx);
                                            }))
                                            .child(icon(Icon::Keyboard, 11., amber))
                                            .when(!compact_pill, |pill| {
                                                pill.child(crate::i18n::tr("同步输入"))
                                            }),
                                    )
                                })
                                .child(tools),
                        )
                    })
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
                            .when_some(pending_restore, |s, (title, herdr_addr)| {
                                s.child(
                                    div()
                                        .relative()
                                        .size_full()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(8.))
                                        .child(icon(
                                            if herdr_addr.is_some() {
                                                Icon::Link
                                            } else {
                                                Icon::Terminal
                                            },
                                            20.,
                                            t.teal,
                                        ))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(t.text_secondary)
                                                .child(crate::i18n::tr(if herdr_addr.is_some() {
                                                    "正在连接 Herdr Core…"
                                                } else {
                                                    "正在恢复会话…"
                                                })),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .font_family("Cascadia Mono")
                                                .text_color(t.muted)
                                                .child(match herdr_addr {
                                                    Some(addr) => format!("{title} · {addr}"),
                                                    None => title,
                                                }),
                                        ),
                                )
                            })
                            .on_drag_move::<WorkspaceGroupDrag>(cx.listener(
                                move |this,
                                      event: &gpui::DragMoveEvent<WorkspaceGroupDrag>,
                                      _,
                                      cx| {
                                    let drag = event.drag(cx);
                                    let source_is_single = this
                                        .workspace
                                        .workspaces
                                        .iter()
                                        .find(|group| group.id == drag.id)
                                        .is_some_and(|group| group.layout.root().tab_count() == 1);
                                    let next = if source_is_single
                                        && Some(drag.id) != target_group_id
                                        && event.bounds.contains(&event.event.position)
                                    {
                                        let zone = resolve_drop_zone(
                                            event.event.position,
                                            event.bounds,
                                            false,
                                        );
                                        zone.edge().map(|_| (pane, zone))
                                    } else {
                                        None
                                    };
                                    if next.is_some()
                                        || this
                                            .workspace
                                            .tab_drop
                                            .is_some_and(|(target, _)| target == pane)
                                    {
                                        if this.workspace.tab_drop != next {
                                            this.workspace.tab_drop = next;
                                            cx.notify();
                                        }
                                    }
                                },
                            ))
                            .on_drop(cx.listener(move |this, drag: &WorkspaceGroupDrag, _, cx| {
                                let edge = this
                                    .workspace
                                    .tab_drop
                                    .filter(|(target, _)| *target == pane)
                                    .and_then(|(_, zone)| zone.edge());
                                this.workspace.tab_drop = None;
                                if let Some(edge) = edge {
                                    this.merge_workspace_group_into_pane(drag.id, pane, edge, cx);
                                }
                            }))
                            .on_drag_move::<PaneDrag>(cx.listener(
                                move |this, event: &gpui::DragMoveEvent<PaneDrag>, _, cx| {
                                    let drag = event.drag(cx);
                                    let next = if drag.pane != pane
                                        && event.bounds.contains(&event.event.position)
                                    {
                                        let zone = resolve_drop_zone(
                                            event.event.position,
                                            event.bounds,
                                            true,
                                        );
                                        zone.edge().map(|_| (pane, zone))
                                    } else {
                                        None
                                    };
                                    if next.is_some()
                                        || this
                                            .workspace
                                            .tab_drop
                                            .is_some_and(|(target, _)| target == pane)
                                    {
                                        if this.workspace.tab_drop != next {
                                            this.workspace.tab_drop = next;
                                            cx.notify();
                                        }
                                    }
                                },
                            ))
                            .on_drop(cx.listener(move |this, drag: &PaneDrag, _, cx| {
                                let edge = this
                                    .workspace
                                    .tab_drop
                                    .filter(|(target, _)| *target == pane)
                                    .and_then(|(_, zone)| zone.edge());
                                this.workspace.tab_drop = None;
                                if let Some(edge) = edge
                                    && drag.pane != pane
                                {
                                    this.split_existing_tab(drag.tab, pane, edge, cx);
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
        let group_index = self.workspace.find_pane_group(menu.pane)?;
        let layout = &self.workspace.workspaces[group_index].layout;
        let pane_tabs = layout
            .root()
            .tabs(menu.pane)
            .map(|ts| ts.len())
            .unwrap_or(0);
        let multi_pane = layout.root().leaf_count() > 1;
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
                (
                    "tab-split-right",
                    "向右拆分为分屏",
                    Icon::SplitHorizontal,
                    DropEdge::Right,
                ),
                (
                    "tab-split-down",
                    "向下拆分为分屏",
                    Icon::SplitVertical,
                    DropEdge::Bottom,
                ),
            ] {
                items = items.child(
                    button(id, "", ButtonStyle::Ghost, t)
                        .w_full()
                        .justify_start()
                        .text_color(t.text_secondary)
                        .child(icon(mark, 13., t.muted))
                        .child(crate::i18n::tr(label))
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
                    .child(crate::i18n::tr("合并到相邻窗格"))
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
            ("tab-reset-terminal", "重置终端状态", Icon::RotateCw, false),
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
            menu_rows.push((
                "tab-herdr-kill",
                "终止 Herdr 进程 (hc kill)",
                Icon::Trash,
                true,
            ));
        }
        for (id, label, mark, danger) in menu_rows {
            items = items.child(
                button(id, "", ButtonStyle::Ghost, t)
                    .w_full()
                    .justify_start()
                    .text_color(if danger { t.danger } else { t.text_secondary })
                    .child(icon(mark, 13., if danger {
                        t.danger
                    } else if id == "tab-reset-terminal" {
                        t.info
                    } else {
                        t.muted
                    }))
                    .child(crate::i18n::tr(label))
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
                            "tab-reset-terminal" => this.reset_terminal(menu.tab, cx),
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
        let group_index = self.workspace.find_pane_group(pane)?;
        let layout = &self.workspace.workspaces[group_index].layout;
        let multi_pane = layout.root().leaf_count() > 1;
        let broadcast_input = self.workspace.workspaces[group_index].broadcast_input;
        let active_tab = layout.root().active_tab(pane);
        let (is_herdr, active_cwd) = active_tab
            .and_then(|tab| self.workspace.tabs.get(&tab))
            .map(|entry| {
                let v = entry.view.read(cx);
                (
                    v.request.herdr_address.is_some(),
                    v.request.spec.cwd.clone(),
                )
            })
            .unwrap_or((false, None));
        let has_herdr_bin = self.workspace.herdr_bin.is_some();
        let teal = t.teal;

        let is_focused_pane = layout.focused_pane() == pane;
        let timeline_exposed_on_header = !multi_pane || is_focused_pane;

        let mut items = div()
            .id("pane-actions-menu")
            .w(px(258.))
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
                .gap(px(10.))
                .rounded(px(7.))
                .justify_between()
                .text_color(if active_mark {
                    t.text
                } else {
                    t.text_secondary
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(icon(mark, 13., mark_color))
                        .child(crate::i18n::tr(label)),
                )
                .when(active_mark, |s| s.child(icon(Icon::Check, 12., t.accent)))
                .when(!active_mark, |s| {
                    s.when_some(shortcut, |s, key| {
                        s.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(10.))
                                .text_color(t.muted)
                                .child(key),
                        )
                    })
                })
        };

        if let Some(pane_tabs) = layout.root().tabs(pane).filter(|tabs| tabs.len() > 1) {
            for &tab in pane_tabs {
                let Some(entry) = self.workspace.tabs.get(&tab) else {
                    continue;
                };
                let view = entry.view.read(cx);
                let title = display_tab_title(
                    self.state
                        .project(&view.request.project_id)
                        .map(|project| project.name.as_str()),
                    &view.request.title,
                );
                let project = self.state.project(&view.request.project_id);
                let cli_tool = resolve_effective_cli_tool(
                    &view.request.cli_tool,
                    project.map(|project| project.cli_tool.as_str()),
                    view.request.herdr_address.as_deref(),
                    false,
                );
                items = items.child(
                    button(
                        format!("pane-select-tab-{}", tab.0),
                        "",
                        ButtonStyle::Ghost,
                        t,
                    )
                    .w_full()
                    .h(px(29.))
                    .justify_start()
                    .gap(px(8.))
                    .child(cli_brand_logo(&cli_tool, 13., t))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(title),
                    )
                    .when(active_tab == Some(tab), |row| {
                        row.child(icon(Icon::Check, 12., t.accent))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.workspace.pane_menu = None;
                        this.activate_terminal(tab, window, cx);
                    })),
                );
            }
            items = items.child(div().h(px(1.)).my(px(4.)).bg(t.border_subtle));
        }

        if let Some(tab) = active_tab {
            items = items.child(
                menu_row(
                    "pane-menu-session",
                    Icon::Terminal,
                    t.muted,
                    "当前终端操作…",
                    None,
                    false,
                )
                .on_click(cx.listener(
                    move |this, event: &gpui::ClickEvent, _, cx| {
                        this.workspace.pane_menu = None;
                        this.workspace.tab_menu = Some(TabMenu {
                            tab,
                            pane,
                            position: event.position(),
                        });
                        cx.notify();
                    },
                )),
            );
            items = items.child(
                menu_row(
                    "pane-menu-reset-terminal",
                    Icon::RotateCw,
                    t.info,
                    "重置终端状态",
                    None,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.workspace.pane_menu = None;
                    this.reset_terminal(tab, cx);
                })),
            );
            items = items.child(
                menu_row(
                    "pane-menu-export-log",
                    Icon::FileText,
                    t.text_secondary,
                    "导出终端输出",
                    None,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.workspace.pane_menu = None;
                    this.export_terminal_log(tab, cx);
                })),
            );
        }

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
                Some("Ctrl+Shift+D"),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.workspace.pane_menu = None;
                this.workspace.focus_pane_in_owner(pane);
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
                this.workspace.focus_pane_in_owner(pane);
                this.split_terminal(SplitAxis::Vertical, cx);
            })),
        );

        if !is_herdr && has_herdr_bin {
            items = items.child(
                menu_row(
                    "pane-menu-split-herdr",
                    Icon::Link,
                    teal,
                    "向右新建 Herdr 互通分屏",
                    None,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.workspace.pane_menu = None;
                    this.workspace.focus_pane_in_owner(pane);
                    this.split_herdr_terminal(SplitAxis::Horizontal, cx);
                })),
            );
        }

        if multi_pane {
            items = items
                .child(
                    menu_row(
                        "pane-menu-broadcast-input",
                        Icon::Keyboard,
                        t.amber,
                        if broadcast_input {
                            "关闭同步输入"
                        } else {
                            "同步输入到所有分屏"
                        },
                        Some("Ctrl+Shift+I"),
                        broadcast_input,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.workspace.pane_menu = None;
                        this.toggle_broadcast_input(cx);
                    })),
                )
                .child(
                    menu_row(
                        "pane-menu-detach-tab",
                        Icon::ExternalLink,
                        t.accent,
                        "拆出为独立标签",
                        None,
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.detach_pane_to_tab(pane, cx);
                    })),
                )
                .child(
                    menu_row(
                        "pane-menu-unsplit-all",
                        Icon::Merge,
                        t.muted,
                        "还原全部分屏为独立标签",
                        None,
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.unsplit_active_workspace_to_tabs(cx);
                    })),
                );
        }

        let mut tools_section = div()
            .pt(px(4.))
            .mt(px(4.))
            .border_t_1()
            .border_color(t.border_subtle);

        tools_section = tools_section.child(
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
                this.workspace.focus_pane_in_owner(pane);
                this.open_terminal_find(window, cx);
            })),
        );
        if !timeline_exposed_on_header {
            tools_section = tools_section.child(
                menu_row(
                    "pane-menu-timeline",
                    Icon::Timeline,
                    if self.workspace.right_drawer == Some(RightDrawerTab::Timeline) {
                        t.accent
                    } else {
                        t.muted
                    },
                    "实时时间轴",
                    None,
                    self.workspace.right_drawer == Some(RightDrawerTab::Timeline),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.workspace.pane_menu = None;
                    this.workspace.focus_pane_in_owner(pane);
                    this.toggle_timeline_drawer(cx);
                })),
            );
            tools_section = tools_section.child(
                menu_row(
                    "pane-menu-files",
                    Icon::Folder,
                    if self.workspace.right_drawer == Some(RightDrawerTab::Files) {
                        t.accent
                    } else {
                        t.muted
                    },
                    "项目文件与预览",
                    None,
                    self.workspace.right_drawer == Some(RightDrawerTab::Files),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.workspace.pane_menu = None;
                    this.workspace.focus_pane_in_owner(pane);
                    this.toggle_files_drawer(cx);
                })),
            );
        }
        tools_section = tools_section.child(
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
                this.workspace.focus_pane_in_owner(pane);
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
        let custom_name = self
            .state
            .project(&view.request.project_id)
            .map(|p| p.name.as_str());
        let tab_title = display_tab_title(custom_name, &view.request.title);
        let subagents: Vec<SubagentEntry> = view.agent.subagents.clone();
        let active_count = view.agent.active_subagents();
        let status_label = crate::i18n::tr(view.agent.status.label());
        let status_detail = view.agent.status_detail.clone();
        let purple = t.violet;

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
                                        .child(format!(
                                            "{tab_title} · {}",
                                            crate::i18n::tr("智能体运行态")
                                        )),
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
                                    Some(detail) => format!(
                                        "{}{status_label} · {detail}",
                                        crate::i18n::tr("当前状态：")
                                    ),
                                    None => format!(
                                        "{}{status_label}",
                                        crate::i18n::tr("当前状态：")
                                    ),
                                }),
                        )
                        .when(subagents.is_empty(), |s| {
                            s.child(
                                div()
                                    .py(px(10.))
                                    .text_size(px(11.))
                                    .text_color(t.muted)
                                    .child(if active_count > 0 {
                                        match crate::i18n::current_locale() {
                                            crate::i18n::Locale::En => format!("{active_count} subagents running in background"),
                                            crate::i18n::Locale::ZhTw => format!("偵測到 {active_count} 個子代理正在背景執行"),
                                            crate::i18n::Locale::Ja => format!("{active_count} 件のサブエージェントが実行中"),
                                            crate::i18n::Locale::ZhCn => format!("检测到 {active_count} 个子代理正在后台运行"),
                                        }
                                    } else {
                                        crate::i18n::tr("当前暂无活跃子代理").into()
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
                                        .child(crate::i18n::tr(if sub.active {
                                            "运行中"
                                        } else {
                                            "已完成"
                                        })),
                                )
                        })),
                )
                .into_any_element(),
        )
    }

    fn render_files_drawer(&self, drawer_w: f32, t: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let active_tab = self.workspace.active()?;
        let terminal = self.workspace.tabs.get(&active_tab)?.view.read(cx);
        let active_project_id = terminal.request.project_id.clone();
        let has_project = !active_project_id.is_empty() && self.state.project(&active_project_id).is_some();
        let added_files = terminal.added_files.clone();
        let added_count = added_files.len();
        let root = self.workspace.file_explorer.root().map(Path::to_path_buf);
        let entries = self.workspace.file_explorer.entries().to_vec();
        let last_error = self.workspace.file_explorer.last_error().map(str::to_owned);
        let timeline_count = terminal.agent.timeline.len();
        let header_top = if t.is_dark {
            t.surface.opacity(0.92)
        } else {
            t.surface
        };
        let sky = t.info;
        let violet = t.violet;
        let teal = t.teal;

        let tab_switcher = div()
            .h(px(28.))
            .p(px(2.))
            .rounded(px(8.))
            .bg(t.input_bg)
            .border_1()
            .border_color(t.border_subtle)
            .flex()
            .items_center()
            .gap(px(2.))
            .child(drawer_tab_segment(
                "right-drawer-timeline-tab-files-view",
                Icon::Timeline,
                "时间轴",
                timeline_count,
                false,
                t,
                cx.listener(|this, _, _, cx| {
                    this.set_right_drawer(Some(RightDrawerTab::Timeline), cx)
                }),
            ))
            .child(drawer_tab_segment(
                "right-drawer-files-tab-files-view",
                Icon::Folder,
                "文件",
                added_count,
                true,
                t,
                cx.listener(|this, _, _, cx| {
                    this.set_right_drawer(Some(RightDrawerTab::Files), cx)
                }),
            ));

        let header_actions = div()
            .flex()
            .items_center()
            .gap(px(3.))
            .flex_shrink_0()
            .child(
                icon_button("close-file-drawer", Icon::X, "收起工作区面板", t)
                    .w(px(22.))
                    .h(px(22.))
                    .rounded(px(6.))
                    .on_click(cx.listener(|this, _, _, cx| this.set_right_drawer(None, cx))),
            );

        let cwd_toolbar_actions = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .flex_shrink_0()
            .when(has_project, |actions| {
                let pid = active_project_id.clone();
                actions.child(
                    icon_button("manage-linked-dirs", Icon::Link, "管理关联文件夹", t)
                        .w(px(21.))
                        .h(px(21.))
                        .rounded(px(5.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_linked_dirs(&pid, cx);
                        })),
                )
            })
            .child(
                icon_button("refresh-file-tree", Icon::RotateCw, "刷新目录", t)
                    .w(px(21.))
                    .h(px(21.))
                    .rounded(px(5.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.request_file_explorer_scan(cx);
                    })),
            )
            .when_some(root.clone(), |actions, cwd| {
                actions.child(
                    icon_button("open-file-tree-explorer", Icon::FolderSearch, "在资源管理器打开", t)
                        .w(px(21.))
                        .h(px(21.))
                        .rounded(px(5.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_explorer(cwd.clone(), cx);
                        })),
                )
            });

        let mut sections = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col();

        if !added_files.is_empty() {
            let gallery = added_files
                .iter()
                .map(|item| (Some(item.seq), item.path.clone()))
                .collect::<Vec<_>>();
            let cards = added_files.iter().enumerate().map(|(index, item)| {
                let path = item.path.clone();
                let copy_path = path.clone();
                let insert_path = path.clone();
                let preview_path = path.clone();
                let gallery_for_card = gallery.clone();
                let session_seq = item.seq;
                let is_image = item.is_image;
                let dimensions = item.dimensions;
                let size_label = if let Some((width, height)) = dimensions {
                    format!("{width}×{height} · {}", format_file_size(item.size_bytes))
                } else if item.is_image {
                    format!("{} · {}", format_file_size(item.size_bytes), item.time_label)
                } else {
                    format_file_size(item.size_bytes)
                };
                let filename = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.to_string_lossy().into_owned());
                let file_tint = if item.is_image {
                    violet
                } else if item.path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| {
                    matches!(ext.to_ascii_lowercase().as_str(), "md" | "markdown" | "mdx")
                }) {
                    sky
                } else {
                    teal
                };
                div()
                    .id(("added-file-card", index))
                    .h(px(48.))
                    .px(px(7.))
                    .rounded(px(9.))
                    .bg(t.input_bg.opacity(0.7))
                    .border_1()
                    .border_color(t.border_subtle)
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .hover(|style| style.bg(t.surface_hover).border_color(t.border_strong))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_inline_file_preview(
                            preview_path.clone(),
                            Some(session_seq),
                            gallery_for_card.clone(),
                            cx,
                        );
                    }))
                    .child(
                        div()
                            .w(px(34.))
                            .h(px(34.))
                            .flex_shrink_0()
                            .rounded(px(6.))
                            .overflow_hidden()
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.border_subtle)
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(item.is_image && path.exists(), |frame| {
                                frame.child(
                                    img(path.clone())
                                        .size_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                            })
                            .when(!item.is_image || !path.exists(), |frame| {
                                frame.child(icon(
                                    if item.is_image { Icon::Image } else { Icon::File },
                                    17.,
                                    file_tint,
                                ))
                            }),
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
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .px(px(4.5))
                                            .py(px(0.5))
                                            .rounded(px(4.))
                                            .bg(sky.opacity(0.15))
                                            .text_color(sky)
                                            .font_family("Cascadia Mono")
                                            .text_size(px(9.))
                                            .child(format!("#{session_seq}")),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_size(px(11.))
                                            .text_color(t.text)
                                            .child(filename),
                                    ),
                            )
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(px(9.5))
                                    .font_family("Cascadia Mono")
                                    .text_color(t.muted)
                                    .child(size_label),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(1.))
                            .child(
                                icon_button(
                                    format!("added-file-copy-{index}"),
                                    Icon::Copy,
                                    if is_image { "复制图片" } else { "复制路径" },
                                    t,
                                )
                                .w(px(22.))
                                .h(px(22.))
                                .rounded(px(5.))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if is_image {
                                        this.copy_image_file_async(copy_path.clone(), cx);
                                    } else {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_path.to_string_lossy().into_owned()));
                                        this.message(Ok("已复制路径".into()), cx);
                                    }
                                })),
                            )
                            .child(
                                icon_button(
                                    format!("added-file-insert-{index}"),
                                    Icon::Plus,
                                    "重新插入当前终端",
                                    t,
                                )
                                .w(px(22.))
                                .h(px(22.))
                                .rounded(px(5.))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.insert_path_into_active_terminal(&insert_path, is_image, cx);
                                })),
                            ),
                    )
            });
            sections = sections.child(
                div()
                    .px(px(10.))
                    .pt(px(8.))
                    .pb(px(5.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_secondary)
                            .child(icon(Icon::Paperclip, 12., sky))
                            .child(crate::i18n::tr("会话素材"))
                            .child(
                                div()
                                    .px(px(5.))
                                    .py(px(1.))
                                    .rounded_full()
                                    .bg(sky.opacity(0.14))
                                    .text_size(px(9.))
                                    .font_family("Cascadia Mono")
                                    .text_color(sky)
                                    .child(added_count.to_string()),
                            ),
                    )
                    .child(
                        button("clear-added-files", "清空", ButtonStyle::Ghost, t)
                            .h(px(21.))
                            .px(px(6.))
                            .text_size(px(10.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(entry) = this.workspace.tabs.get(&active_tab) {
                                    entry.view.update(cx, |view, cx| {
                                        view.added_files.clear();
                                        cx.emit(TerminalEvent::Changed);
                                    });
                                }
                                cx.notify();
                            })),
                    ),
            );
            sections = sections.child(
                div()
                    .id("added-files-list")
                    .max_h(px(236.))
                    .flex_shrink_0()
                    .overflow_y_scroll()
                    .px(px(10.))
                    .pt(px(6.))
                    .pb(px(8.))
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .children(cards),
            );
        }

        let root_copy = root.clone();
        sections = sections.child(
            div()
                .h(px(30.))
                .flex_shrink_0()
                .px(px(8.))
                .bg(t.pane_header.opacity(0.45))
                .border_b_1()
                .border_color(t.border_subtle)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(5.))
                .child(
                    div()
                        .id("file-drawer-cwd-bar")
                        .flex_1()
                        .min_w_0()
                        .h(px(22.))
                        .px(px(4.))
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_hover.opacity(0.6)))
                        .text_size(px(10.5))
                        .text_color(t.muted)
                        .child(icon(Icon::Folder, 11.5, default_folder_color(t.is_dark)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(root.as_ref().map_or_else(
                                    || crate::i18n::tr("当前目录未设置").to_owned(),
                                    |path| shorten_display_path(path),
                                )),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(cwd) = &root_copy {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    cwd.to_string_lossy().into_owned(),
                                ));
                                this.message(Ok("已复制当前目录路径".into()), cx);
                            }
                        })),
                )
                .child(cwd_toolbar_actions),
        );

        let tree_rows = entries.iter().enumerate().map(|(index, entry)| {
            let path = entry.path.clone();
            let copy_path = path.clone();
            let insert_path = path.clone();
            let kind = entry.kind;
            let is_dir = entry.is_dir;
            let expanded = entry.expanded;
            let dimmed = entry.dimmed;
            let depth = entry.depth;
            let name = entry.name.clone();
            let size_label = format_file_size(entry.size_bytes);
            let tint = match kind {
                ExplorerFileKind::Folder => default_folder_color(t.is_dark),
                ExplorerFileKind::Markdown => sky,
                ExplorerFileKind::Image => violet,
                ExplorerFileKind::Code => teal,
                ExplorerFileKind::Text | ExplorerFileKind::Binary => t.muted,
            };
            let mark = match kind {
                ExplorerFileKind::Folder => if expanded { Icon::FolderOpen } else { Icon::Folder },
                ExplorerFileKind::Markdown => Icon::FileText,
                ExplorerFileKind::Image => Icon::Image,
                ExplorerFileKind::Code => Icon::FileCode,
                ExplorerFileKind::Text | ExplorerFileKind::Binary => Icon::File,
            };
            let row_group = format!("file-row-group-{index}");
            div()
                .id(("file-row", index))
                .group(row_group.clone())
                .h(px(27.))
                .pl(px(6. + depth as f32 * 13.))
                .pr(px(6.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .gap(px(5.5))
                .cursor_pointer()
                .when(dimmed, |style| style.opacity(0.62))
                .hover(|style| style.bg(t.surface_hover).opacity(1.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if is_dir {
                        let scan = this.workspace.file_explorer.toggle_dir(&path);
                        let worker = cx.background_executor().spawn(async move { scan.run() });
                        cx.spawn(async move |this, cx| {
                            let (generation, entries, last_error) = worker.await;
                            let _ = this.update(cx, |this, cx| {
                                if this.workspace.file_explorer.apply_scan_result(generation, entries, last_error) {
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                    } else {
                        let parent = path.parent();
                        let preview_gallery = this
                            .workspace
                            .file_explorer
                            .entries()
                            .iter()
                            .filter(|sibling| {
                                !sibling.is_dir
                                    && sibling.path.parent() == parent
                                    && matches!(
                                        sibling.kind,
                                        ExplorerFileKind::Markdown
                                            | ExplorerFileKind::Image
                                            | ExplorerFileKind::Code
                                            | ExplorerFileKind::Text
                                    )
                            })
                            .map(|sibling| (None, sibling.path.clone()))
                            .collect::<Vec<_>>();
                        this.open_inline_file_preview(path.clone(), None, preview_gallery, cx);
                    }
                }))
                .child(if is_dir {
                    icon(
                        if expanded { Icon::ChevronDown } else { Icon::ChevronRight },
                        10.,
                        t.muted,
                    )
                } else {
                    icon(Icon::ChevronRight, 10., gpui::transparent_black())
                })
                .child(icon(mark, 14., tint))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_size(px(11.5))
                        .text_color(if is_dir { t.text } else { t.text_secondary })
                        .child(name),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(3.))
                        .child(
                            icon_button(
                                format!("file-row-copy-{index}"),
                                Icon::Copy,
                                "复制路径",
                                t,
                            )
                            .w(px(20.))
                            .h(px(19.))
                            .rounded(px(4.))
                            .opacity(0.)
                            .group_hover(row_group.clone(), |style| style.opacity(1.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    copy_path.to_string_lossy().into_owned(),
                                ));
                                this.message(Ok("已复制路径".into()), cx);
                            })),
                        )
                        .child(
                            div()
                                .id(("file-row-at", index))
                                .h(px(18.))
                                .px(px(5.))
                                .rounded(px(4.))
                                .bg(t.surface)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .items_center()
                                .text_size(px(9.5))
                                .font_family("Cascadia Mono")
                                .text_color(t.accent)
                                .opacity(0.)
                                .group_hover(row_group.clone(), |style| style.opacity(1.))
                                .hover(|style| {
                                    style
                                        .bg(t.accent.opacity(0.15))
                                        .border_color(t.accent.opacity(0.45))
                                })
                                .cursor_pointer()
                                .child("@")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.insert_path_into_active_terminal(&insert_path, true, cx);
                                })),
                        )
                        .when(!is_dir, |right| {
                            right.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(9.5))
                                    .font_family("Cascadia Mono")
                                    .text_color(t.muted)
                                    .group_hover(row_group, |style| {
                                        style.w(px(0.)).overflow_hidden().opacity(0.)
                                    })
                                    .child(size_label),
                            )
                        }),
                )
        });
        let mut tree = div()
            .id("workspace-file-tree")
            .flex_1()
            .min_h_0()
            .track_scroll(&self.workspace.file_tree_scroll)
            .overflow_y_scroll()
            .px(px(6.))
            .py(px(6.))
            .flex()
            .flex_col()
            .gap(px(1.))
            .children(tree_rows);
        if let Some(error) = last_error {
            tree = tree.child(
                div()
                    .px(px(6.))
                    .py(px(8.))
                    .text_size(px(10.5))
                    .line_height(relative(1.45))
                    .text_color(t.danger)
                    .child(error),
            );
        } else if entries.is_empty() {
            tree = tree.child(
                div()
                    .px(px(8.))
                    .py(px(10.))
                    .text_size(px(10.5))
                    .text_color(t.muted)
                    .child(crate::i18n::tr(if root.is_some() {
                        "此目录暂无文件"
                    } else {
                        "当前终端未设置工作目录"
                    })),
            );
        }

        Some(
            div()
                .id("file-drawer")
                .w(px(drawer_w))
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
                        .px(px(9.))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(header_top, 0.),
                            linear_color_stop(t.pane_header, 1.),
                        ))
                        .border_b_1()
                        .border_color(t.border_subtle.opacity(0.95))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(5.))
                        .child(tab_switcher)
                        .child(header_actions),
                )
                .child(sections.child(tree))
                .into_any_element(),
        )
    }

    fn render_timeline_drawer(&self, drawer_w: f32, t: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.workspace.right_drawer == Some(RightDrawerTab::Files) {
            if self.workspace.inline_preview.is_some() {
                return self.render_inline_preview_drawer(drawer_w, t, cx);
            }
            return self.render_files_drawer(drawer_w, t, cx);
        }
        if self.workspace.right_drawer != Some(RightDrawerTab::Timeline) {
            return None;
        }
        let active_tab = self.workspace.active()?;
        let entry = self.workspace.tabs.get(&active_tab)?;
        let view = entry.view.read(cx);
        let custom_name = self
            .state
            .project(&view.request.project_id)
            .map(|p| p.name.as_str());
        let tab_title = display_tab_title(custom_name, &view.request.title);
        let filter = self.workspace.timeline_filter;
        let all_events: Vec<TimelineEvent> = view.agent.timeline.clone();
        let total_count = all_events.len();
        let added_count = view.added_files.len();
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

        let sky = t.info;
        let history_for_tab = match &self.workspace.history_timeline {
            HistoryTimelineState::Loading { tab } if *tab == active_tab => Some((true, None, None)),
            HistoryTimelineState::Loaded {
                tab,
                result,
                expanded,
            } if *tab == active_tab => Some((false, Some((result.clone(), *expanded)), None)),
            HistoryTimelineState::Error { tab, message } if *tab == active_tab => {
                Some((false, None, Some(message.clone())))
            }
            _ => None,
        };
        let history_loading = history_for_tab.as_ref().is_some_and(|(loading, _, _)| *loading);
        let history_loaded = history_for_tab
            .as_ref()
            .and_then(|(_, loaded, _)| loaded.clone());
        let history_error = history_for_tab
            .as_ref()
            .and_then(|(_, _, err)| err.clone());
        let has_history_items = history_loaded
            .as_ref()
            .is_some_and(|(res, _)| !res.items.is_empty());

        let header_top = if t.is_dark {
            t.surface.opacity(0.92)
        } else {
            t.surface
        };
        Some(
            div()
                .id("timeline-drawer")
                .w(px(drawer_w))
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
                        .px(px(11.))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(header_top, 0.),
                            linear_color_stop(t.pane_header, 1.),
                        ))
                        .border_b_1()
                        .border_color(t.border_subtle.opacity(0.95))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.))
                        .child(
                            div()
                                .child(
                                    div()
                                        .h(px(28.))
                                        .p(px(2.))
                                        .rounded(px(8.))
                                        .bg(t.input_bg)
                                        .border_1()
                                        .border_color(t.border_subtle)
                                        .flex()
                                        .items_center()
                                        .gap(px(2.))
                                        .child(drawer_tab_segment(
                                            "right-drawer-timeline-tab",
                                            Icon::Timeline,
                                            "时间轴",
                                            total_count,
                                            self.workspace.right_drawer == Some(RightDrawerTab::Timeline),
                                            t,
                                            cx.listener(|this, _, _, cx| this.set_right_drawer(Some(RightDrawerTab::Timeline), cx)),
                                        ))
                                        .child(drawer_tab_segment(
                                            "right-drawer-files-tab",
                                            Icon::Folder,
                                            "文件",
                                            added_count,
                                            false,
                                            t,
                                            cx.listener(|this, _, _, cx| this.set_right_drawer(Some(RightDrawerTab::Files), cx)),
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .flex_shrink_0()
                                .child(
                                    icon_button("close-timeline-drawer", Icon::X, "收起工作区面板", t)
                                        .w(px(22.))
                                        .h(px(22.))
                                        .rounded(px(6.))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_timeline_drawer(cx);
                                        })),
                                ),
                        ),
                )
                .child(
                    div()
                        .h(px(30.))
                        .flex_shrink_0()
                        .px(px(10.))
                        .bg(t.pane_header.opacity(0.45))
                        .border_b_1()
                        .border_color(t.border_subtle)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.muted)
                                .child(tab_title.clone()),
                        )
                        .child(
                            div()
                                .id("timeline-load-history")
                                .h(px(22.))
                                .px(px(8.))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(if history_loaded.is_some() {
                                    sky.opacity(if t.is_dark { 0.16 } else { 0.12 })
                                } else {
                                    t.surface
                                })
                                .border_1()
                                .border_color(if history_loaded.is_some() {
                                    sky.opacity(0.38)
                                } else {
                                    t.border_strong.opacity(0.75)
                                })
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .cursor_pointer()
                                .text_size(px(10.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if history_loaded.is_some() {
                                    sky
                                } else {
                                    t.text_secondary
                                })
                                .hover(|h| h.bg(t.surface_hover).text_color(t.text))
                                .child(icon(
                                    Icon::History,
                                    11.,
                                    if history_loaded.is_some() {
                                        sky
                                    } else {
                                        t.muted
                                    },
                                ))
                                .child(crate::i18n::tr(if history_loading {
                                    "读取中…"
                                } else if history_loaded.is_some() {
                                    "刷新历史"
                                } else {
                                    "近期历史"
                                }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.load_active_history_timeline(active_tab, cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .px(px(10.))
                        .py(px(7.))
                        .border_b_1()
                        .border_color(t.border_subtle)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .p(px(2.))
                                .gap(px(2.))
                                .rounded(px(8.))
                                .bg(t.input_bg)
                                .border_1()
                                .border_color(t.border_subtle)
                                .children(filter_pills.into_iter().enumerate().map(
                                    |(i, (kind, label))| {
                                        let active = filter == kind;
                                        div()
                                            .id(("timeline-filter", i))
                                            .flex_1()
                                            .h(px(22.))
                                            .cursor_pointer()
                                            .rounded(px(6.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(10.5))
                                            .font_weight(if active {
                                                FontWeight::MEDIUM
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .bg(if active {
                                                t.surface
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .when(active, |s| {
                                                s.border_1()
                                                    .border_color(t.border.opacity(0.8))
                                            })
                                            .text_color(if active { t.text } else { t.muted })
                                            .hover(|s| s.text_color(t.text))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.workspace.timeline_filter = kind;
                                                cx.notify();
                                            }))
                                            .child(crate::i18n::tr(label))
                                    },
                                )),
                        ),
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
                        .gap(px(6.))
                        .when(filtered.is_empty() && !has_history_items && !history_loading, |s| {
                            s.child(
                                div()
                                    .py(px(26.))
                                    .px(px(12.))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap(px(7.))
                                    .child(
                                        div()
                                            .w(px(36.))
                                            .h(px(36.))
                                            .rounded(px(10.))
                                            .bg(t.input_bg)
                                            .border_1()
                                            .border_color(t.border_subtle)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(icon(Icon::Timeline, 17., t.muted.opacity(0.75))),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text_secondary)
                                            .text_center()
                                            .child(match crate::i18n::current_locale() {
                                                crate::i18n::Locale::En => format!("No live events for {tab_title}"),
                                                crate::i18n::Locale::ZhTw => format!("{tab_title} 暫無即時節點"),
                                                crate::i18n::Locale::Ja => format!("{tab_title} のライブ履歴はありません"),
                                                crate::i18n::Locale::ZhCn => format!("{tab_title} 暂无实时节点"),
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .text_color(t.muted.opacity(0.85))
                                            .text_center()
                                            .child(crate::i18n::tr("实时记录本次会话提问与工具节点；点击顶部「近期历史」可按需读取历史提问")),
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
                                .relative()
                                .overflow_hidden()
                                .rounded(px(9.))
                                .bg(t.input_bg.opacity(0.62))
                                .border_1()
                                .border_color(t.border_subtle)
                                .when(line_target.is_some(), |s| {
                                    s.cursor_pointer()
                                        .hover(|h| {
                                            h.bg(t.surface_hover)
                                                .border_color(t.border_strong)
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
                                .child(
                                    div()
                                        .w(px(2.5))
                                        .flex_shrink_0()
                                        .bg(dot_color.opacity(0.75)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .px(px(9.))
                                        .py(px(7.))
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(6.))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(5.))
                                                        .child(
                                                            div()
                                                                .w(px(5.5))
                                                                .h(px(5.5))
                                                                .rounded_full()
                                                                .bg(dot_color),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(10.))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(dot_color)
                                                                .child(crate::i18n::tr(ev.kind.label())),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .font_family("Cascadia Mono")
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
                        }))
                        .when(history_loading, |s| {
                            s.child(
                                div()
                                    .p(px(10.))
                                    .rounded(px(9.))
                                    .bg(t.input_bg)
                                    .border_1()
                                    .border_color(sky.opacity(0.28))
                                    .flex()
                                    .items_center()
                                    .gap(px(7.))
                                    .text_size(px(11.))
                                    .text_color(t.text_secondary)
                                    .child(icon(Icon::History, 13., sky))
                                    .child(crate::i18n::tr("正在按需读取会话尾部 3MB 日志…")),
                            )
                        })
                        .when_some(history_error, |s, message| {
                            s.child(
                                div()
                                    .p(px(10.))
                                    .rounded(px(9.))
                                    .bg(t.input_bg)
                                    .border_1()
                                    .border_color(t.border_subtle)
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text_secondary)
                                            .child(crate::i18n::tr("未加载到历史记录")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .text_color(t.muted)
                                            .child(message),
                                    ),
                            )
                        })
                        .when_some(history_loaded, |s, (result, expanded)| {
                            let count = result.items.len();
                            let source_brand = if result.source_label.contains("Claude") {
                                "claude"
                            } else {
                                "codex"
                            };
                            let mut section = div()
                                .when(total_count > 0, |s| {
                                    s.mt(px(4.))
                                        .pt(px(8.))
                                        .border_t_1()
                                        .border_color(t.border_subtle)
                                })
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .px(px(9.))
                                        .py(px(7.))
                                        .rounded(px(9.))
                                        .bg(linear_gradient(
                                            115.,
                                            linear_color_stop(
                                                sky.opacity(if t.is_dark { 0.13 } else { 0.09 }),
                                                0.,
                                            ),
                                            linear_color_stop(t.input_bg, 0.8),
                                        ))
                                        .border_1()
                                        .border_color(sky.opacity(0.26))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(7.))
                                                .min_w_0()
                                                .child(cli_brand_logo(source_brand, 15., t))
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(5.))
                                                        .child(
                                                            div()
                                                                .min_w_0()
                                                                .overflow_hidden()
                                                                .whitespace_nowrap()
                                                                .text_size(px(11.))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(t.text)
                                                                .child(result.source_label.clone()),
                                                        )
                                                        .child(
                                                            div()
                                                                .px(px(5.5))
                                                                .py(px(1.))
                                                                .rounded_full()
                                                                .bg(sky.opacity(0.16))
                                                                .text_size(px(9.5))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(sky)
                                                                .child(format!("{count}")),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(3.))
                                                .flex_shrink_0()
                                                .when(result.truncated, |b| {
                                                    b.child(
                                                        div()
                                                            .px(px(5.))
                                                            .py(px(1.))
                                                            .rounded(px(4.))
                                                            .bg(t.surface)
                                                            .border_1()
                                                            .border_color(t.border_subtle)
                                                            .text_size(px(9.))
                                                            .text_color(t.muted)
                                                            .child(crate::i18n::tr("尾部 3MB")),
                                                    )
                                                })
                                                .child(
                                                    icon_button(
                                                        "clear-history-timeline",
                                                        Icon::X,
                                                        "释放历史列表内存",
                                                        t,
                                                    )
                                                    .w(px(20.))
                                                    .h(px(20.))
                                                    .rounded(px(5.))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.workspace.history_timeline =
                                                            HistoryTimelineState::Idle;
                                                        cx.notify();
                                                    })),
                                                ),
                                        ),
                                );
                            if result.items.is_empty() {
                                section = section.child(
                                    div()
                                        .px(px(10.))
                                        .py(px(12.))
                                        .rounded(px(9.))
                                        .bg(t.input_bg.opacity(0.5))
                                        .border_1()
                                        .border_color(t.border_subtle)
                                        .text_size(px(10.5))
                                        .text_color(t.muted)
                                        .child(crate::i18n::tr("匹配到的历史会话尾部暂无用户提问记录")),
                                );
                            } else {
                                for (idx, item) in result.items.into_iter().enumerate().rev() {
                                    let is_open = expanded == Some(idx);
                                    let copy_text = item.full_text.clone();
                                    let turn_num = idx + 1;
                                    section = section.child(
                                        div()
                                            .id(("history-ev", idx))
                                            .relative()
                                            .overflow_hidden()
                                            .rounded(px(9.))
                                            .bg(if is_open {
                                                t.input_bg
                                            } else {
                                                t.input_bg.opacity(0.62)
                                            })
                                            .border_1()
                                            .border_color(if is_open {
                                                sky.opacity(0.42)
                                            } else {
                                                t.border_subtle
                                            })
                                            .cursor_pointer()
                                            .hover(|h| {
                                                h.bg(t.surface_hover)
                                                    .border_color(sky.opacity(0.32))
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let HistoryTimelineState::Loaded {
                                                    expanded, ..
                                                } = &mut this.workspace.history_timeline
                                                {
                                                    *expanded = if *expanded == Some(idx) {
                                                        None
                                                    } else {
                                                        Some(idx)
                                                    };
                                                    cx.notify();
                                                }
                                            }))
                                            .flex()
                                            .child(
                                                div()
                                                    .w(px(2.5))
                                                    .flex_shrink_0()
                                                    .bg(if is_open {
                                                        sky
                                                    } else {
                                                        sky.opacity(0.45)
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .px(px(9.))
                                                    .py(px(8.))
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(4.))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .justify_between()
                                                            .gap(px(6.))
                                                            .child(
                                                                div()
                                                                    .flex()
                                                                    .items_center()
                                                                    .gap(px(5.))
                                                                    .child(
                                                                        div()
                                                                            .px(px(5.))
                                                                            .py(px(0.5))
                                                                            .rounded(px(4.))
                                                                            .bg(sky.opacity(0.14))
                                                                            .font_family(
                                                                                "Cascadia Mono",
                                                                            )
                                                                            .text_size(px(9.))
                                                                            .font_weight(
                                                                                FontWeight::SEMIBOLD,
                                                                            )
                                                                            .text_color(sky)
                                                                            .child(format!(
                                                                                "#{turn_num}"
                                                                            )),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .font_family(
                                                                                "Cascadia Mono",
                                                                            )
                                                                            .text_size(px(9.5))
                                                                            .text_color(t.muted)
                                                                            .child(item.time_label),
                                                                    ),
                                                            )
                                                            .child(icon(
                                                                if is_open {
                                                                    Icon::ChevronUp
                                                                } else {
                                                                    Icon::ChevronDown
                                                                },
                                                                11.,
                                                                t.muted,
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .pr(px(4.))
                                                            .overflow_hidden()
                                                            .whitespace_nowrap()
                                                            .text_size(px(11.5))
                                                            .text_color(t.text)
                                                            .child(item.title),
                                                    )
                                                    .when(is_open, |card| {
                                                        card.child(
                                                            div()
                                                                .mt(px(2.))
                                                                .p(px(8.))
                                                                .rounded(px(7.))
                                                                .bg(t.surface)
                                                                .border_1()
                                                                .border_color(t.border_subtle)
                                                                .text_size(px(10.5))
                                                                .text_color(t.text_secondary)
                                                                .child(item.full_text),
                                                        )
                                                        .child(
                                                            div()
                                                                .pt(px(2.))
                                                                .flex()
                                                                .justify_end()
                                                                .child(
                                                                    div()
                                                                        .id((
                                                                            "copy-history-ev",
                                                                            idx,
                                                                        ))
                                                                        .h(px(22.))
                                                                        .px(px(8.))
                                                                        .rounded(px(6.))
                                                                        .bg(t.surface)
                                                                        .border_1()
                                                                        .border_color(t.border)
                                                                        .flex()
                                                                        .items_center()
                                                                        .gap(px(4.))
                                                                        .cursor_pointer()
                                                                        .text_size(px(10.))
                                                                        .text_color(t.text)
                                                                        .hover(|h| {
                                                                            h.bg(t.surface_hover)
                                                                        })
                                                                        .child(icon(
                                                                            Icon::Copy,
                                                                            10.5,
                                                                            t.muted,
                                                                        ))
                                                                        .child(crate::i18n::tr("复制提问"))
                                                                        .on_click(cx.listener(
                                                                            move |this, _, _, cx| {
                                                                                cx.stop_propagation(
                                                                                );
                                                                                cx.write_to_clipboard(
                                                                                    gpui::ClipboardItem::new_string(
                                                                                        copy_text
                                                                                            .clone(),
                                                                                    ),
                                                                                );
                                                                                this.message(
                                                                                    Ok("已复制历史提问"
                                                                                        .into()),
                                                                                    cx,
                                                                                );
                                                                            },
                                                                        )),
                                                                ),
                                                        )
                                                    }),
                                            ),
                                    );
                                }
                            }
                            s.child(section)
                        }),
                )
                .into_any_element(),
        )
    }

    fn render_agents_popover(&self, t: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.workspace.agents_popover_open {
            return None;
        }
        let active_tab = self.workspace.active();
        let indigo = t.violet;
        let amber = t.amber;
        let teal = t.teal;

        struct AgentSessionRow {
            tab: TabId,
            title: String,
            cli_tool: String,
            status: AgentStatus,
            duration: Option<String>,
            herdr: Option<String>,
            subagents: usize,
            priority: u8,
        }

        let mut rows: Vec<AgentSessionRow> = self
            .workspace
            .tabs
            .iter()
            .filter_map(|(&tab, entry)| {
                let v = entry.view.read(cx);
                if !v.running() {
                    return None;
                }
                let is_agent = matches!(
                    v.agent.status,
                    AgentStatus::Running | AgentStatus::Attention | AgentStatus::Done
                ) || !v.request.cli_tool.trim().is_empty();
                if !is_agent {
                    return None;
                }
                let priority = match v.agent.status {
                    AgentStatus::Attention => 0,
                    AgentStatus::Running => 1,
                    AgentStatus::Done => 2,
                    _ => 3,
                };
                let project = self.state.project(&v.request.project_id);
                let custom_name = project.map(|p| p.name.as_str());
                Some(AgentSessionRow {
                    tab,
                    title: display_tab_title(custom_name, &v.request.title),
                    cli_tool: resolve_effective_cli_tool(
                        &v.request.cli_tool,
                        project.map(|p| p.cli_tool.as_str()),
                        v.request.herdr_address.as_deref(),
                        false,
                    ),
                    status: v.agent.status,
                    duration: v.agent.duration_label(std::time::Instant::now()),
                    herdr: v.request.herdr_address.clone(),
                    subagents: v.agent.active_subagents(),
                    priority,
                })
            })
            .collect();
        rows.sort_by_key(|r| (r.priority, r.tab.0));
        if rows.is_empty() {
            return None;
        }

        let count = rows.len();
        Some(
            div()
                .id("agents-popover")
                .absolute()
                .bottom(px(32.))
                .left(px(10.))
                .w(px(312.))
                .max_h(px(340.))
                .rounded(px(12.))
                .bg(t.surface)
                .border_1()
                .border_color(t.border_strong)
                .shadow_lg()
                .overflow_hidden()
                .occlude()
                .flex()
                .flex_col()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.workspace.agents_popover_open = false;
                    cx.notify();
                }))
                .child(
                    div()
                        .h(px(36.))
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
                                .child(
                                    div()
                                        .w(px(7.))
                                        .h(px(7.))
                                        .rounded_full()
                                        .bg(indigo),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.text)
                                        .child(crate::i18n::tr("活跃智能体会话")),
                                )
                                .child(
                                    div()
                                        .px(px(5.5))
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(indigo.opacity(0.16))
                                        .text_size(px(9.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(indigo)
                                        .child(format!("{count}")),
                                ),
                        )
                        .child(
                            icon_button("close-agents-popover", Icon::X, "关闭列表", t)
                                .w(px(20.))
                                .h(px(20.))
                                .rounded_full()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.workspace.agents_popover_open = false;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .id("agents-popover-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p(px(5.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .children(rows.into_iter().map(|row| {
                            let is_current = active_tab == Some(row.tab);
                            let (status_label, status_color) = match row.status {
                                AgentStatus::Running => ("运行中", indigo),
                                AgentStatus::Attention => ("待确认", amber),
                                AgentStatus::Done => ("已完成", t.green),
                                AgentStatus::Failed => ("异常", t.danger),
                                _ => ("就绪", t.muted),
                            };
                            div()
                                .id(("agent-popover-row", row.tab.0))
                                .h(px(36.))
                                .px(px(8.))
                                .rounded(px(8.))
                                .bg(if is_current {
                                    t.selected
                                } else {
                                    gpui::transparent_black()
                                })
                                .border_1()
                                .border_color(if is_current {
                                    indigo.opacity(0.32)
                                } else {
                                    gpui::transparent_black()
                                })
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .cursor_pointer()
                                .hover(|h| h.bg(t.surface_hover))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.workspace.agents_popover_open = false;
                                    this.activate_terminal(row.tab, window, cx);
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(cli_brand_logo(&row.cli_tool, 16., t))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_size(px(11.5))
                                                .font_weight(if is_current {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::MEDIUM
                                                })
                                                .text_color(t.text)
                                                .child(row.title),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .when_some(row.herdr, |s, addr| {
                                            s.child(
                                                div()
                                                    .px(px(5.))
                                                    .py(px(1.))
                                                    .rounded_full()
                                                    .bg(teal.opacity(0.14))
                                                    .text_size(px(9.5))
                                                    .font_family("Cascadia Mono")
                                                    .text_color(teal)
                                                    .child(addr),
                                            )
                                        })
                                        .when(row.subagents > 0, |s| {
                                            s.child(
                                                div()
                                                    .px(px(4.5))
                                                    .py(px(1.))
                                                    .rounded_full()
                                                    .bg(indigo.opacity(0.15))
                                                    .text_size(px(9.5))
                                                    .text_color(indigo)
                                                    .child(format!("+{}", row.subagents)),
                                            )
                                        })
                                        .when_some(row.duration, |s, duration| {
                                            s.child(
                                                div()
                                                    .text_size(px(9.5))
                                                    .font_family("Cascadia Mono")
                                                    .text_color(t.muted)
                                                    .child(duration),
                                            )
                                        })
                                        .child(
                                            div()
                                                .px(px(6.))
                                                .py(px(1.5))
                                                .rounded_full()
                                                .bg(status_color.opacity(0.15))
                                                .flex()
                                                .items_center()
                                                .gap(px(4.))
                                                .text_size(px(9.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(status_color)
                                                .child(
                                                    div()
                                                        .w(px(4.5))
                                                        .h(px(4.5))
                                                        .rounded_full()
                                                        .bg(status_color),
                                                )
                                                .child(crate::i18n::tr(status_label)),
                                        ),
                                )
                        })),
                )
                .into_any_element(),
        )
    }

    fn render_workspace_tab_bar(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let mut tabs = div()
            .id("workspace-tab-strip")
            .h_full()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(4.))
            .overflow_x_scroll();

        for (index, group) in self.workspace.workspaces.iter().enumerate() {
            let group_id = group.id;
            let is_active = index == self.workspace.active_workspace;
            let root = group.layout.root();
            let pane_count = root.leaf_count();
            let mut visible_panes = Vec::new();
            collect_visible_pane_tabs(root, &mut visible_panes);
            let mut titles = Vec::new();
            let mut herdr_addresses = Vec::new();
            let mut cwds = Vec::new();
            let mut aggregate_status = AgentStatus::Idle;
            let mut any_running = false;
            let mut total_subagents = 0usize;
            let mut tooltip_duration = None;
            let mut active_cli_tool = String::new();
            let mut visible_cli_tools = Vec::new();
            for (_, active_tab) in &visible_panes {
                let Some(tab) = active_tab else {
                    continue;
                };
                if let Some(entry) = self.workspace.tabs.get(tab) {
                    let view = entry.view.read(cx);
                    let project = self.state.project(&view.request.project_id);
                    visible_cli_tools.push(resolve_effective_cli_tool(
                        &view.request.cli_tool,
                        project.map(|project| project.cli_tool.as_str()),
                        view.request.herdr_address.as_deref(),
                        false,
                    ));
                } else if let Some(saved) = self.workspace.pending_restore_tabs.get(tab) {
                    let project = saved
                        .project_id
                        .as_deref()
                        .and_then(|id| self.state.project(id));
                    visible_cli_tools.push(resolve_effective_cli_tool(
                        saved.cli_tool.as_deref().unwrap_or_default(),
                        project.map(|project| project.cli_tool.as_str()),
                        saved.herdr_address.as_deref(),
                        saved.shell_only,
                    ));
                }
            }

            let mut group_tabs = Vec::new();
            collect_pane_tabs(root, &mut group_tabs);
            for tab in group_tabs {
                let visible = visible_panes.iter().any(|(_, active)| *active == Some(tab));
                let Some(entry) = self.workspace.tabs.get(&tab) else {
                    if let Some(saved) = self.workspace.pending_restore_tabs.get(&tab) {
                        let project = saved
                            .project_id
                            .as_deref()
                            .and_then(|id| self.state.project(id));
                        let title = display_tab_title(
                            project.map(|project| project.name.as_str()),
                            &saved.title,
                        );
                        if visible && !titles.contains(&title) {
                            titles.push(title);
                        }
                        if let Some(cwd) = &saved.cwd
                            && !cwds.contains(cwd)
                        {
                            cwds.push(cwd.clone());
                        }
                        if root.active_tab(group.layout.focused_pane()) == Some(tab) {
                            active_cli_tool = resolve_effective_cli_tool(
                                saved.cli_tool.as_deref().unwrap_or_default(),
                                project.map(|project| project.cli_tool.as_str()),
                                saved.herdr_address.as_deref(),
                                saved.shell_only,
                            );
                        }
                        any_running = true;
                        if aggregate_status_priority(aggregate_status)
                            < aggregate_status_priority(AgentStatus::Running)
                        {
                            aggregate_status = AgentStatus::Running;
                        }
                    }
                    continue;
                };
                let view = entry.view.read(cx);
                let project = self.state.project(&view.request.project_id);
                let title = display_tab_title(
                    project.map(|project| project.name.as_str()),
                    &view.request.title,
                );
                if visible && !titles.contains(&title) {
                    titles.push(title);
                }
                if let Some(address) = &view.request.herdr_address
                    && !herdr_addresses.contains(address)
                {
                    herdr_addresses.push(address.clone());
                }
                if let Some(cwd) = &view.request.spec.cwd {
                    let cwd = cwd.to_string_lossy().into_owned();
                    if !cwds.contains(&cwd) {
                        cwds.push(cwd);
                    }
                }
                any_running |= view.running();
                if aggregate_status_priority(view.agent.status)
                    > aggregate_status_priority(aggregate_status)
                {
                    aggregate_status = view.agent.status;
                    tooltip_duration = view.agent.duration_label(std::time::Instant::now());
                }
                total_subagents += view.agent.active_subagents();
                if root.active_tab(group.layout.focused_pane()) == Some(tab) {
                    active_cli_tool = resolve_effective_cli_tool(
                        &view.request.cli_tool,
                        project.map(|project| project.cli_tool.as_str()),
                        view.request.herdr_address.as_deref(),
                        false,
                    );
                    if tooltip_duration.is_none() {
                        tooltip_duration = view.agent.duration_label(std::time::Instant::now());
                    }
                }
            }
            if visible_cli_tools.is_empty() {
                visible_cli_tools.push(active_cli_tool.clone());
            }
            if titles.is_empty() {
                titles.push(crate::i18n::tr("终端").into());
            }
            let title = titles.join(" · ");
            let status_color: Hsla = if aggregate_status == AgentStatus::Idle && !any_running {
                t.muted
            } else if aggregate_status == AgentStatus::Idle {
                t.green
            } else {
                rgb(aggregate_status.color_hex()).into()
            };
            let herdr_chip = if pane_count > 1 {
                if herdr_addresses.len() > 1 {
                    Some((herdr_addresses.join("↔"), true))
                } else {
                    Some((
                        match crate::i18n::current_locale() {
                            crate::i18n::Locale::En => format!("{pane_count} panes"),
                            crate::i18n::Locale::ZhTw => format!("{pane_count}分割"),
                            crate::i18n::Locale::Ja => format!("{pane_count}分割"),
                            crate::i18n::Locale::ZhCn => format!("{pane_count}分屏"),
                        },
                        false,
                    ))
                }
            } else {
                herdr_addresses
                    .first()
                    .map(|address| (address.clone(), true))
            };
            let drag_payload = WorkspaceGroupDrag {
                id: group_id,
                title: title.clone(),
                cli_tools: visible_cli_tools.clone(),
                theme: t,
            };
            let group_name = gpui::SharedString::from(format!("workspace-tab-{}", group_id.0));
            let title_for_tooltip = title.clone();
            let cwd_for_tooltip = (!cwds.is_empty()).then(|| cwds.join("\n"));
            let herdr_for_tooltip =
                (!herdr_addresses.is_empty()).then(|| herdr_addresses.join(" ↔ "));
            let tooltip_status = Some(aggregate_status);
            let active_top = if t.is_dark {
                t.surface_hover.opacity(0.95)
            } else {
                t.surface
            };
            let active_bottom = if t.is_dark {
                t.surface
            } else {
                t.surface_hover.opacity(0.5)
            };

            tabs = tabs.child(
                div()
                    .id(group_name.clone())
                    .group(group_name.clone())
                    .relative()
                    .h(px(30.))
                    .max_w(px(340.))
                    .min_w(px(82.))
                    .px(px(9.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if is_active {
                        t.border_strong.opacity(0.9)
                    } else {
                        t.border_subtle.opacity(0.42)
                    })
                    .bg(t.surface.opacity(if t.is_dark { 0.22 } else { 0.38 }))
                    .when(is_active, |style| {
                        style
                            .bg(linear_gradient(
                                180.,
                                linear_color_stop(active_top, 0.),
                                linear_color_stop(active_bottom, 1.),
                            ))
                            .shadow(vec![BoxShadow {
                                color: hsla(0., 0., 0., if t.is_dark { 0.26 } else { 0.06 }),
                                offset: point(px(0.), px(1.)),
                                blur_radius: px(3.),
                                spread_radius: px(0.),
                            }])
                    })
                    .text_color(if is_active { t.text } else { t.muted })
                    .cursor_pointer()
                    .hover(|style| style.bg(t.surface_hover).text_color(t.text))
                    .tooltip(move |_, cx| {
                        let title = title_for_tooltip.clone();
                        let cwd = cwd_for_tooltip.clone();
                        let duration = tooltip_duration.clone();
                        let herdr_address = herdr_for_tooltip.clone();
                        cx.new(move |_| TabTooltip {
                            title,
                            pane_count: Some(pane_count),
                            cwd,
                            status: tooltip_status,
                            duration,
                            herdr_address,
                            theme: t,
                        })
                        .into()
                    })
                    .on_drag(drag_payload, |drag, _, _, cx| cx.new(|_| drag.clone()))
                    .drag_over::<WorkspaceGroupDrag>(move |style, _, _, _| {
                        style.border_color(t.accent).bg(t.accent.opacity(0.16))
                    })
                    .on_drop(cx.listener(move |this, drag: &WorkspaceGroupDrag, _, cx| {
                        this.workspace.reorder_group(drag.id, group_id);
                        this.save_workspace_session(cx);
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.workspace.tab_menu = None;
                        this.workspace.pane_menu = None;
                        if let Some(index) = this
                            .workspace
                            .workspaces
                            .iter()
                            .position(|group| group.id == group_id)
                        {
                            this.switch_workspace(index, window, cx);
                        }
                    }))
                    .child(
                        div()
                            .w(px(10.))
                            .h(px(10.))
                            .rounded_full()
                            .bg(status_color.opacity(if any_running { 0.22 } else { 0. }))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(status_color)),
                    )
                    .child(cli_brand_stack(&visible_cli_tools, 15., 18., 12., 3, t))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_size(px(11.5))
                            .font_weight(if is_active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .child(title),
                    )
                    .when_some(herdr_chip, |style, (label, is_teal)| {
                        let teal: Hsla = rgb(0x14b8a6).into();
                        style.child(
                            div()
                                .h(px(17.))
                                .px(px(5.))
                                .rounded_full()
                                .bg(if is_teal {
                                    teal.opacity(0.14)
                                } else {
                                    t.input_bg
                                })
                                .border_1()
                                .border_color(if is_teal {
                                    teal.opacity(0.36)
                                } else {
                                    t.border_subtle
                                })
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .font_family("Cascadia Mono")
                                .text_size(px(9.))
                                .text_color(if is_teal { teal } else { t.muted })
                                .child(label),
                        )
                    })
                    .when(total_subagents > 0, |style| {
                        let purple: Hsla = rgb(0xa78bfa).into();
                        style.child(
                            div()
                                .h(px(17.))
                                .px(px(5.))
                                .rounded_full()
                                .bg(purple.opacity(0.16))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(3.))
                                .text_size(px(9.))
                                .text_color(purple)
                                .child(icon(Icon::Zap, 9., purple))
                                .child(total_subagents.to_string()),
                        )
                    })
                    .child(
                        icon_button(
                            format!("workspace-close-{}", group_id.0),
                            Icon::X,
                            "关闭工作区",
                            t,
                        )
                        .w(px(18.))
                        .h(px(18.))
                        .rounded_full()
                        .opacity(if is_active { 0.72 } else { 0. })
                        .group_hover(group_name, |style| style.opacity(1.))
                        .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.workspace.pane_menu = None;
                            this.workspace.tab_menu = None;
                            this.workspace.close_confirm = Some(CloseConfirmPopover {
                                target: CloseConfirmTarget::Workspace(group_id),
                                position: point(
                                    (event.position().x - px(96.)).max(px(10.)),
                                    event.position().y + px(14.),
                                ),
                                pane_count,
                            });
                            cx.notify();
                        })),
                    ),
            );
        }

        let active_tab = self.workspace.active();
        let active_files = active_tab
            .and_then(|tab| self.workspace.tabs.get(&tab))
            .map(|entry| entry.view.read(cx).added_files.len())
            .unwrap_or(0);
        let files_open = self.workspace.right_drawer == Some(RightDrawerTab::Files);
        let timeline_open = self.workspace.right_drawer == Some(RightDrawerTab::Timeline);
        let focused_pane = self
            .workspace
            .current_group()
            .map(|group| group.layout.focused_pane());
        let sky: Hsla = rgb(0x38bdf8).into();
        let files_btn: AnyElement = if active_files > 0 {
            div()
                .id("workspace-files")
                .h(px(27.))
                .px(px(8.))
                .rounded(px(7.))
                .bg(if files_open {
                    t.accent.opacity(0.16)
                } else {
                    t.surface.opacity(0.62)
                })
                .border_1()
                .border_color(if files_open {
                    t.accent.opacity(0.38)
                } else {
                    t.border_subtle
                })
                .flex()
                .items_center()
                .gap(px(4.))
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_hover).border_color(t.border_strong))
                .tooltip(move |_, cx| {
                    cx.new(|_| crate::ui::components::Tip("文件与会话素材", t))
                        .into()
                })
                .child(icon(
                    Icon::Paperclip,
                    15.,
                    if files_open { t.accent } else { sky },
                ))
                .child(
                    div()
                        .font_family("Cascadia Mono")
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(10.5))
                        .text_color(if files_open {
                            t.accent
                        } else {
                            t.text_secondary
                        })
                        .child(active_files.to_string()),
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_files_drawer(cx)))
                .into_any_element()
        } else {
            icon_button(
                "workspace-files",
                Icon::Folder,
                if files_open {
                    "收起文件面板"
                } else {
                    "项目文件与预览"
                },
                t,
            )
            .w(px(27.))
            .h(px(27.))
            .rounded(px(7.))
            .when(files_open, |style| {
                style
                    .bg(t.accent.opacity(0.16))
                    .border_1()
                    .border_color(t.accent.opacity(0.35))
                    .text_color(t.accent)
            })
            .on_click(cx.listener(|this, _, _, cx| this.toggle_files_drawer(cx)))
            .into_any_element()
        };
        let tool_buttons = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(2.))
            .child(
                icon_button(
                    "workspace-new-terminal",
                    Icon::Plus,
                    "新建终端标签 (Ctrl+Shift+T)",
                    t,
                )
                .w(px(27.))
                .h(px(27.))
                .rounded(px(7.))
                .on_click(cx.listener(|this, _, _, cx| this.new_terminal(cx))),
            )
            .child(files_btn)
            .child(
                icon_button(
                    "workspace-timeline",
                    Icon::Timeline,
                    if timeline_open {
                        "收起时间轴"
                    } else {
                        "时间轴"
                    },
                    t,
                )
                .w(px(27.))
                .h(px(27.))
                .rounded(px(7.))
                .when(timeline_open, |style| {
                    style
                        .bg(t.accent.opacity(0.16))
                        .border_1()
                        .border_color(t.accent.opacity(0.35))
                        .text_color(t.accent)
                })
                .on_click(cx.listener(|this, _, _, cx| this.toggle_timeline_drawer(cx))),
            )
            .child(
                icon_button("workspace-more", Icon::MoreHorizontal, "窗格操作", t)
                    .w(px(27.))
                    .h(px(27.))
                    .rounded(px(7.))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if let Some(pane) = focused_pane {
                                if this.workspace.pane_menu.is_some_and(|m| m.pane == pane) {
                                    this.workspace.pane_menu = None;
                                } else {
                                    let pos = event.position;
                                    this.workspace.pane_menu = Some(PaneMenu {
                                        pane,
                                        position: point(
                                            (pos.x - px(244.)).max(px(10.)),
                                            pos.y + px(18.),
                                        ),
                                    });
                                }
                            }
                            cx.notify();
                        }),
                    ),
            );
        let header_top = if t.is_dark {
            t.surface.opacity(0.92)
        } else {
            t.surface
        };
        div()
            .id("workspace-tab-bar")
            .h(px(42.))
            .flex_shrink_0()
            .px(px(10.))
            .gap(px(8.))
            .flex()
            .items_center()
            .overflow_hidden()
            .bg(linear_gradient(
                180.,
                linear_color_stop(header_top, 0.),
                linear_color_stop(t.pane_header, 1.),
            ))
            .border_b_1()
            .border_color(t.border_subtle.opacity(0.95))
            .drag_over::<PaneDrag>(move |s, _, _, _| {
                s.bg(t.accent.opacity(0.10))
                    .border_b_1()
                    .border_color(t.accent)
            })
            .on_drop(cx.listener(|this, drag: &PaneDrag, _, cx| {
                this.workspace.tab_drop = None;
                this.detach_pane_to_tab(drag.pane, cx);
            }))
            .child(tabs)
            .child(tool_buttons)
            .into_any_element()
    }

    fn render_close_confirm_popover(
        &self,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let confirm = self.workspace.close_confirm?;
        let prompt = match confirm.target {
            CloseConfirmTarget::Workspace(_) if confirm.pane_count > 1 => {
                match crate::i18n::current_locale() {
                    crate::i18n::Locale::En => format!("Close workspace ({} panes)?", confirm.pane_count),
                    crate::i18n::Locale::ZhTw => format!("關閉此工作區（含 {} 個分割）？", confirm.pane_count),
                    crate::i18n::Locale::Ja => format!("このワークスペース（{}ペイン）を閉じますか？", confirm.pane_count),
                    crate::i18n::Locale::ZhCn => format!("关闭此工作区（含 {} 个分屏）？", confirm.pane_count),
                }
            }
            CloseConfirmTarget::Workspace(_) => crate::i18n::tr("确认关闭此终端标签？").to_owned(),
            CloseConfirmTarget::Pane(_) => crate::i18n::tr("确认关闭此分屏终端？").to_owned(),
        };
        let target = confirm.target;
        Some(
            deferred(
                anchored()
                    .position(confirm.position)
                    .snap_to_window()
                    .child(
                        div()
                            .id("tab-close-confirm-popover")
                            .px(px(10.))
                            .py(px(8.))
                            .rounded(px(9.))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.border_strong)
                            .shadow_lg()
                            .occlude()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                                this.workspace.close_confirm = None;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text)
                                    .child(prompt),
                            )
                            .child(
                                button("confirm-close-cancel", "取消", ButtonStyle::Ghost, t)
                                    .h(px(24.))
                                    .px(px(8.))
                                    .rounded(px(6.))
                                    .text_size(px(11.))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.workspace.close_confirm = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                button("confirm-close-ok", "关闭", ButtonStyle::Danger, t)
                                    .h(px(24.))
                                    .px(px(9.))
                                    .rounded(px(6.))
                                    .bg(t.danger.opacity(0.14))
                                    .border_1()
                                    .border_color(t.danger.opacity(0.38))
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.workspace.close_confirm = None;
                                        match target {
                                            CloseConfirmTarget::Workspace(group_id) => {
                                                if let Some(index) = this
                                                    .workspace
                                                    .workspaces
                                                    .iter()
                                                    .position(|group| group.id == group_id)
                                                {
                                                    this.close_workspace_group(index, cx);
                                                }
                                            }
                                            CloseConfirmTarget::Pane(tab) => {
                                                this.close_terminal(tab, cx);
                                            }
                                        }
                                    })),
                            ),
                    ),
            )
            .with_priority(4)
            .into_any_element(),
        )
    }

    pub fn render_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let vp = window.viewport_size();
        self.workspace.viewport_size = (f32::from(vp.width), f32::from(vp.height));
        let drawer_w = self.effective_right_drawer_width(f32::from(vp.width));
        if std::mem::take(&mut self.workspace.modal_focus_pending) {
            window.focus(&self.focus);
        }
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
        let fill_workspace_wallpaper = settings
            .bg_fill_workspace
            .then_some(wallpaper.clone())
            .flatten();
        let bg_is_contain = settings.bg_fit == "contain";
        let bg_opacity = settings.bg_opacity.clamp(0.05, 1.0);
        let bg_darken = settings.bg_darken.clamp(0.0, 0.95);

        let root = self
            .workspace
            .current_group()
            .map(|group| group.layout.root().clone());
        let pane = root.as_ref().map(|root| {
            self.workspace
                .current_group()
                .and_then(|group| group.maximized)
                .and_then(|pane| find_pane(root, pane))
                .unwrap_or(root)
        });
        let content = if root.as_ref().is_none_or(|root| root.tab_count() == 0) {
            let has_wallpaper = wallpaper.is_some();
            div()
                .relative()
                .size_full()
                .min_w_0()
                .rounded(px(12.))
                .overflow_hidden()
                .bg(if has_wallpaper {
                    t.pane.opacity(0.84)
                } else {
                    t.pane
                })
                .border_1()
                .border_color(t.border)
                .flex()
                .items_center()
                .justify_center()
                .p(px(28.))
                .when_some(
                    (!settings.bg_fill_workspace)
                        .then_some(wallpaper.clone())
                        .flatten(),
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
                                .opacity((bg_opacity + 0.20).clamp(0.24, 0.90)),
                        )
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .bg(t.pane.opacity((bg_darken * 0.85).clamp(0.22, 0.72))),
                        )
                    },
                )
                .when(!has_wallpaper, |s| {
                    s.child(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(linear_gradient(
                                145.,
                                linear_color_stop(
                                    t.accent.opacity(if t.is_dark { 0.06 } else { 0.04 }),
                                    0.,
                                ),
                                linear_color_stop(gpui::transparent_black(), 0.55),
                            )),
                    )
                })
                .child(
                    div()
                        .relative()
                        .w(px(456.))
                        .max_w_full()
                        .px(px(28.))
                        .py(px(26.))
                        .rounded(px(16.))
                        .bg(t.surface.opacity(if has_wallpaper {
                            if t.is_dark { 0.80 } else { 0.88 }
                        } else {
                            if t.is_dark { 0.62 } else { 0.92 }
                        }))
                        .border_1()
                        .border_color(t.border_strong.opacity(if t.is_dark { 0.75 } else { 0.85 }))
                        .shadow(vec![BoxShadow {
                            color: hsla(0., 0., 0., if t.is_dark { 0.42 } else { 0.12 }),
                            offset: point(px(0.), px(14.)),
                            blur_radius: px(36.),
                            spread_radius: px(-8.),
                        }])
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(16.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(10.))
                                .child(clideck_logo(56.))
                                .child(
                                    div()
                                        .text_size(px(20.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.text)
                                        .child("CliDeck"),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(t.muted)
                                        .text_center()
                                        .child(crate::i18n::tr("按 Ctrl+Shift+T 新建终端，或从左侧项目列表双击启动")),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(8.))
                                .child(
                                    button("empty-terminal", "", ButtonStyle::Primary, t)
                                        .flex_1()
                                        .h(px(36.))
                                        .gap(px(6.))
                                        .rounded(px(9.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(tinted_icon(Icon::Play, 13., t.accent_fg))
                                        .child(crate::i18n::tr("打开终端"))
                                        .on_click(cx.listener(|this, _, _, cx| this.new_terminal(cx))),
                                )
                                .when_some(
                                    self.workspace
                                        .saved_session
                                        .as_ref()
                                        .filter(|s| s.tab_count() > 0),
                                    |row, snapshot| {
                                        row.child(
                                            button("restore-workspace", "", ButtonStyle::Secondary, t)
                                                .flex_1()
                                                .h(px(36.))
                                                .rounded(px(9.))
                                                .gap(px(6.))
                                                .child(icon(Icon::History, 13., t.accent))
                                                .child(match crate::i18n::current_locale() {
                                                    crate::i18n::Locale::En => format!("Restore Last Session ({})", snapshot.tab_count()),
                                                    crate::i18n::Locale::ZhTw => format!("恢復上次工作台 ({})", snapshot.tab_count()),
                                                    crate::i18n::Locale::Ja => format!("前回を復元 ({})", snapshot.tab_count()),
                                                    crate::i18n::Locale::ZhCn => format!("恢复上次工作台 ({})", snapshot.tab_count()),
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.restore_saved_workspace(cx)
                                                })),
                                        )
                                    },
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .pt(px(10.))
                                .border_t_1()
                                .border_color(t.border_subtle)
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(6.))
                                .child(
                                    button("empty-new-project", "", ButtonStyle::Ghost, t)
                                        .h(px(28.))
                                        .px(px(10.))
                                        .rounded(px(7.))
                                        .gap(px(5.))
                                        .text_size(px(11.5))
                                        .child(icon(Icon::Plus, 12.5, t.muted))
                                        .child(crate::i18n::tr("新建项目"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_project(None, None, false, window, cx)
                                        })),
                                )
                                .child(
                                    div().w(px(1.)).h(px(12.)).bg(t.border_subtle),
                                )
                                .child(
                                    button("empty-snippets", "", ButtonStyle::Ghost, t)
                                        .h(px(28.))
                                        .px(px(10.))
                                        .rounded(px(7.))
                                        .gap(px(5.))
                                        .text_size(px(11.5))
                                        .child(icon(Icon::Bookmark, 12., t.muted))
                                        .child(crate::i18n::tr("Prompt 片段库"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_snippets(window, cx)
                                        })),
                                )
                                .child(
                                    div().w(px(1.)).h(px(12.)).bg(t.border_subtle),
                                )
                                .child(
                                    button("empty-palette", "", ButtonStyle::Ghost, t)
                                        .h(px(28.))
                                        .px(px(10.))
                                        .rounded(px(7.))
                                        .gap(px(5.))
                                        .text_size(px(11.5))
                                        .child(icon(Icon::Command, 12., t.muted))
                                        .child(crate::i18n::tr("命令面板"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_palette(&crate::ui::OpenPalette, window, cx)
                                        })),
                                ),
                        )
                        .when_some(
                            self.workspace
                                .saved_session
                                .as_ref()
                                .filter(|s| s.tab_count() > 0),
                            |s, snapshot| {
                                s.child(
                                    div()
                                        .w_full()
                                        .pt(px(8.))
                                        .border_t_1()
                                        .border_color(t.border_subtle)
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(5.))
                                        .children(snapshot.summary_titles(4).into_iter().map(
                                            |title| {
                                                div()
                                                    .max_w(px(136.))
                                                    .min_w_0()
                                                    .px(px(7.))
                                                    .py(px(2.))
                                                    .rounded(px(5.))
                                                    .bg(t.input_bg)
                                                    .border_1()
                                                    .border_color(t.border_subtle)
                                                    .text_size(px(10.5))
                                                    .text_color(t.muted)
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .child(title)
                                            },
                                        ))
                                        .when(snapshot.tab_count() > 4, |row| {
                                            row.child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(t.muted)
                                                    .child("…"),
                                            )
                                        })
                                        .child(
                                            icon_button(
                                                "clear-saved-workspace",
                                                Icon::X,
                                                "清除上次工作区记录",
                                                t,
                                            )
                                            .w(px(18.))
                                            .h(px(18.))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                WorkspaceSessionSnapshot::clear(
                                                    this.state.paths.session_path(),
                                                );
                                                this.workspace.saved_session = None;
                                                cx.notify();
                                            })),
                                        ),
                                )
                            },
                        ),
                )
                .into_any_element()
        } else {
            let width = f32::from(window.viewport_size().width)
                - 16.
                - if self.workspace.right_drawer.is_some() {
                    drawer_w + 8.0
                } else {
                    0.0
                }
                - if self.sidebar_hidden {
                    0.
                } else {
                    self.active_sidebar_width() + 4.
                };
            self.render_pane(pane.expect("workspace pane"), width, cx)
        };
        let workspace_tab_bar = self.render_workspace_tab_bar(t, cx);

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
        if let Some(group) = self.workspace.current_group() {
            collect_visible_pane_tabs(group.layout.root(), &mut visible_pane_tabs);
        }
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
        let herdr_status_pill: Option<(String, bool, String)> = if visible_herdr_addrs.len() >= 2 {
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
        let mut running_agent_tool_values = Vec::new();
        let mut attention_tab: Option<TabId> = None;
        let mut attention_count = 0usize;
        let mut total_subagents = 0usize;
        let mut subagent_tab: Option<TabId> = None;
        let mut ordered_tabs = Vec::new();
        let mut ordered_tab_ids = HashSet::new();
        for group in &self.workspace.workspaces {
            let mut group_tabs = Vec::new();
            collect_pane_tabs(group.layout.root(), &mut group_tabs);
            for tab_id in group_tabs {
                if ordered_tab_ids.insert(tab_id) {
                    ordered_tabs.push(tab_id);
                }
            }
        }
        let mut remaining_tabs: Vec<_> = self
            .workspace
            .tabs
            .keys()
            .copied()
            .filter(|tab_id| !ordered_tab_ids.contains(tab_id))
            .collect();
        remaining_tabs.sort_by_key(|tab_id| tab_id.0);
        ordered_tabs.extend(remaining_tabs);

        for tab_id in ordered_tabs {
            let Some(entry) = self.workspace.tabs.get(&tab_id) else {
                continue;
            };
            let view = entry.view.read(cx);
            if !view.running() {
                continue;
            }
            match view.agent.status {
                AgentStatus::Running => {
                    running_agents += 1;
                    let project = self.state.project(&view.request.project_id);
                    running_agent_tool_values.push(resolve_effective_cli_tool(
                        &view.request.cli_tool,
                        project.map(|project| project.cli_tool.as_str()),
                        view.request.herdr_address.as_deref(),
                        false,
                    ));
                }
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
        let running_agent_tools =
            dedupe_brand_tools(running_agent_tool_values.iter().map(String::as_str));

        let purple = t.violet;
        let amber = t.amber;
        let teal = t.teal;
        let tab_menu = self.render_tab_context_menu(t, cx);
        let pane_menu = self.render_pane_menu(t, cx);
        let close_confirm_popover = self.render_close_confirm_popover(t, cx);
        let subagent_drawer = self.render_subagent_drawer(t, cx);
        let agents_popover = self.render_agents_popover(t, cx);
        let timeline_drawer = self.render_timeline_drawer(drawer_w, t, cx);
        let resizing_right = self.right_resizing;
        let resize_handle = timeline_drawer.is_some().then(|| {
            div()
                .id("right-drawer-resize")
                .group("right-drawer-grab")
                .w(px(8.))
                .h_full()
                .flex_shrink_0()
                .cursor(CursorStyle::ResizeLeftRight)
                .flex()
                .items_center()
                .justify_center()
                .tooltip(move |_, cx| {
                    cx.new(|_| crate::ui::components::Tip("左右拖动调整宽度 · 双击恢复默认", t))
                        .into()
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                        if event.click_count >= 2 {
                            this.right_resizing = false;
                            if this.is_right_inline_preview_active() {
                                this.state.settings.right_preview_width = 468.0;
                            } else {
                                this.state.settings.right_drawer_width = 308.0;
                            }
                            if let Err(error) = this
                                .state
                                .settings
                                .save(this.state.paths.settings_path())
                                .map_err(|error| error.to_string())
                            {
                                this.message(Err(error), cx);
                            }
                        } else {
                            this.right_resizing = true;
                            this.right_resize_start_x = f32::from(event.position.x);
                            this.right_resize_start_w = drawer_w;
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .w(px(2.))
                        .h(px(if resizing_right { 40. } else { 28. }))
                        .rounded_full()
                        .bg(if resizing_right {
                            t.accent
                        } else {
                            t.border_subtle
                        })
                        .group_hover("right-drawer-grab", move |style| {
                            style.h(px(40.)).bg(t.accent.opacity(0.85))
                        }),
                )
        });
        let agents_open = self.workspace.agents_popover_open;
        let herdr_active_count = if self.workspace.herdr_server.running {
            self.workspace.herdr_terminals.len()
        } else {
            0
        };
        let memory_bytes = self.workspace.process_memory_bytes;
        let zoomed_font = active_info
            .as_ref()
            .filter(|_| self.workspace.zoom.abs() > 0.05)
            .map(|(_, _, font_size)| *font_size);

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
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .rounded(px(12.))
                            .overflow_hidden()
                            .child(workspace_tab_bar)
                            .child(div().flex_1().min_h_0().min_w_0().child(content)),
                    )
                    .when_some(resize_handle, |s, handle| s.child(handle))
                    .when_some(timeline_drawer, |s, drawer| s.child(drawer)),
            )
            // Ultra-clean borderless status bar (Zed/Linear telemetry aesthetic: crisp icons, hairline dividers, zero pill clutter)
            .child(
                div()
                    .relative()
                    .h(px(26.))
                    .flex_shrink_0()
                    .px(px(12.))
                    .border_t_1()
                    .border_color(t.border_subtle.opacity(0.8))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .bg(if settings.bg_fill_workspace && wallpaper.is_some() {
                        t.titlebar.opacity(0.86)
                    } else {
                        t.titlebar
                    })
                    .text_size(px(11.))
                    .text_color(t.muted)
                    // Left: live CWD + Git branch + Herdr link + AI Agent/Subagent/Attention telemetry
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .gap(px(2.))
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
                                        .gap(px(5.))
                                        .cursor_pointer()
                                        .hover(|h| h.bg(t.surface_hover).text_color(t.text))
                                        .child(icon(
                                            Icon::Folder,
                                            11.5,
                                            default_folder_color(t.is_dark),
                                        ))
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
                                s.child(div().w(px(1.)).h(px(10.)).mx(px(4.)).bg(t.border_subtle))
                                    .child(
                                        div()
                                            .h(px(20.))
                                            .max_w(px(160.))
                                            .px(px(6.))
                                            .rounded(px(5.))
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .text_size(px(11.))
                                            .text_color(t.green)
                                            .child(icon(Icon::GitBranch, 11., t.green))
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .child(branch),
                                            ),
                                    )
                            })
                            .when_some(herdr_status_pill, |s, (label, linked, copy_text)| {
                                let pill_color = if linked { teal } else { amber };
                                s.child(div().w(px(1.)).h(px(10.)).mx(px(4.)).bg(t.border_subtle))
                                    .child(
                                        div()
                                            .id("status-herdr-link")
                                            .h(px(20.))
                                            .px(px(6.))
                                            .rounded(px(5.))
                                            .flex()
                                            .items_center()
                                            .gap(px(5.))
                                            .cursor_pointer()
                                            .hover(|h| h.bg(t.surface_hover).text_color(t.text))
                                            .child(
                                                div()
                                                    .w(px(5.5))
                                                    .h(px(5.5))
                                                    .rounded_full()
                                                    .bg(pill_color),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(t.text_secondary)
                                                    .child(label),
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.write_to_clipboard(
                                                    gpui::ClipboardItem::new_string(
                                                        copy_text.clone(),
                                                    ),
                                                );
                                                this.message(
                                                    Ok(format!(
                                                        "已复制 Herdr 会话地址：{copy_text}"
                                                    )),
                                                    cx,
                                                );
                                            })),
                                    )
                            })
                            .when(active_cwd.is_none(), |s| {
                                s.child(
                                    div()
                                        .h(px(20.))
                                        .px(px(4.))
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(
                                            div().w(px(5.5)).h(px(5.5)).rounded_full().bg(t.muted),
                                        )
                                        .child(match crate::i18n::current_locale() {
                                            crate::i18n::Locale::En => format!("{} projects ready", self.state.projects.len()),
                                            crate::i18n::Locale::ZhTw => format!("{} 個專案就緒", self.state.projects.len()),
                                            crate::i18n::Locale::Ja => format!("{} プロジェクト待機中", self.state.projects.len()),
                                            crate::i18n::Locale::ZhCn => format!("{} 个项目就绪", self.state.projects.len()),
                                        }),
                                )
                            })
                            .when(running_agents > 0, |s| {
                                s.child(div().w(px(1.)).h(px(10.)).mx(px(4.)).bg(t.border_subtle))
                                    .child(
                                        div()
                                            .id("status-running-agents")
                                            .h(px(20.))
                                            .px(px(6.))
                                            .rounded(px(5.))
                                            .when(agents_open, |el| el.bg(purple.opacity(0.14)))
                                            .flex()
                                            .items_center()
                                            .gap(px(5.))
                                            .cursor_pointer()
                                            .hover(|h| h.bg(t.surface_hover))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.workspace.agents_popover_open =
                                                        !this.workspace.agents_popover_open;
                                                    cx.notify();
                                                }),
                                            )
                                            .child(
                                                div()
                                                    .w(px(5.5))
                                                    .h(px(5.5))
                                                    .rounded_full()
                                                    .bg(purple),
                                            )
                                            .child(cli_brand_stack(
                                                &running_agent_tools,
                                                13.,
                                                17.,
                                                11.,
                                                4,
                                                t,
                                            ))
                                            .child(
                                                div()
                                                    .font_family("Cascadia Mono")
                                                    .text_size(px(11.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(purple)
                                                    .child(format!("{running_agents}")),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(t.text_secondary)
                                                    .child(crate::i18n::tr("智能体运行中")),
                                            )
                                            .child(icon(
                                                if agents_open {
                                                    Icon::ChevronDown
                                                } else {
                                                    Icon::ChevronUp
                                                },
                                                10.,
                                                t.muted,
                                            )),
                                    )
                            })
                            .when(total_subagents > 0, |s| {
                                let target = subagent_tab.or(active_tab_id);
                                let sub_open = self.workspace.subagent_drawer_tab.is_some();
                                s.child(div().w(px(1.)).h(px(10.)).mx(px(4.)).bg(t.border_subtle))
                                    .child(
                                        div()
                                            .id("status-subagents")
                                            .h(px(20.))
                                            .px(px(6.))
                                            .rounded(px(5.))
                                            .when(sub_open, |el| el.bg(purple.opacity(0.14)))
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .cursor_pointer()
                                            .hover(|h| h.bg(t.surface_hover))
                                            .child(icon(Icon::Zap, 11., purple))
                                            .child(
                                                div()
                                                    .font_family("Cascadia Mono")
                                                    .text_size(px(11.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(purple)
                                                    .child(format!("{total_subagents}")),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(t.text_secondary)
                                                    .child(crate::i18n::tr("子代理")),
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    if let Some(tab) = target {
                                                        this.workspace.subagent_drawer_tab =
                                                            if this.workspace.subagent_drawer_tab
                                                                == Some(tab)
                                                            {
                                                                None
                                                            } else {
                                                                Some(tab)
                                                            };
                                                        cx.notify();
                                                    }
                                                }),
                                            ),
                                    )
                            })
                            .when(attention_count > 0, |s| {
                                s.child(div().w(px(1.)).h(px(10.)).mx(px(4.)).bg(t.border_subtle))
                                    .child(
                                        div()
                                            .id("status-attention")
                                            .h(px(20.))
                                            .px(px(6.))
                                            .rounded(px(5.))
                                            .flex()
                                            .items_center()
                                            .gap(px(5.))
                                            .cursor_pointer()
                                            .hover(move |h| h.bg(amber.opacity(0.14)))
                                            .child(
                                                div()
                                                    .w(px(5.5))
                                                    .h(px(5.5))
                                                    .rounded_full()
                                                    .bg(amber),
                                            )
                                            .child(
                                                div()
                                                    .font_family("Cascadia Mono")
                                                    .text_size(px(11.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(amber)
                                                    .child(format!("{attention_count}")),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(amber)
                                                    .child(crate::i18n::tr("待确认")),
                                            )
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if let Some(tab) = attention_tab {
                                                    this.activate_terminal(tab, window, cx);
                                                }
                                            })),
                                    )
                            }),
                    )
                    // Right: hairline-separated flat telemetry (update / Herdr active / zoom / RAM)
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .when_some(
                                match &self.update_state {
                                    crate::updater::UpdateState::Available(info) => {
                                        let v = &info.version;
                                        Some(match crate::i18n::current_locale() {
                                            crate::i18n::Locale::En => format!("Update v{v}"),
                                            crate::i18n::Locale::ZhTw => format!("發現新版本 v{v}"),
                                            crate::i18n::Locale::Ja => format!("新バージョン v{v}"),
                                            crate::i18n::Locale::ZhCn => format!("发现新版本 v{v}"),
                                        })
                                    }
                                    crate::updater::UpdateState::Downloading { info, progress } => {
                                        let v = &info.version;
                                        let label = match progress.percent() {
                                            Some(p) => match crate::i18n::current_locale() {
                                                crate::i18n::Locale::En => format!("Downloading v{v} · {p}%"),
                                                crate::i18n::Locale::ZhTw => format!("下載 v{v} · {p}%"),
                                                crate::i18n::Locale::Ja => format!("ダウンロード中 v{v} · {p}%"),
                                                crate::i18n::Locale::ZhCn => format!("下载 v{v} · {p}%"),
                                            },
                                            None => match crate::i18n::current_locale() {
                                                crate::i18n::Locale::En => format!("Downloading v{v}…"),
                                                crate::i18n::Locale::ZhTw => format!("正在下載 v{v}…"),
                                                crate::i18n::Locale::Ja => format!("v{v} をダウンロード中…"),
                                                crate::i18n::Locale::ZhCn => format!("正在下载 v{v}…"),
                                            },
                                        };
                                        Some(label)
                                    }
                                    crate::updater::UpdateState::ReadyToInstall {
                                        info, ..
                                    } => {
                                        let v = &info.version;
                                        Some(match crate::i18n::current_locale() {
                                            crate::i18n::Locale::En => format!("v{v} ready · Install"),
                                            crate::i18n::Locale::ZhTw => format!("v{v} 已就緒 · 點擊安裝"),
                                            crate::i18n::Locale::Ja => format!("v{v} 準備完了・インストール"),
                                            crate::i18n::Locale::ZhCn => format!("v{v} 已就绪 · 点击安装"),
                                        })
                                    }
                                    _ => None,
                                },
                                |s, label| {
                                    s.child(
                                        div()
                                            .id("status-update-pill")
                                            .h(px(20.))
                                            .px(px(6.))
                                            .rounded(px(5.))
                                            .flex()
                                            .items_center()
                                            .gap(px(5.))
                                            .cursor_pointer()
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.accent)
                                            .hover(|h| h.bg(t.accent.opacity(0.14)))
                                            .child(
                                                div()
                                                    .w(px(5.5))
                                                    .h(px(5.5))
                                                    .rounded_full()
                                                    .bg(t.accent),
                                            )
                                            .child(label)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.open_modal_with_focus(
                                                    crate::modals::Modal::Update,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(div().w(px(1.)).h(px(10.)).mx(px(4.)).bg(t.border_subtle))
                                },
                            )
                            .when(herdr_active_count > 0, |s| {
                                s.child(
                                    div()
                                        .id("status-herdr-active")
                                        .h(px(20.))
                                        .px(px(6.))
                                        .rounded(px(5.))
                                        .flex()
                                        .items_center()
                                        .gap(px(5.))
                                        .cursor_pointer()
                                        .hover(|h| h.bg(t.surface_hover))
                                        .child(div().w(px(5.5)).h(px(5.5)).rounded_full().bg(teal))
                                        .child(
                                            div()
                                                .font_family("Cascadia Mono")
                                                .text_size(px(11.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(teal)
                                                .child(format!("{herdr_active_count}")),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(t.text_secondary)
                                                .child(crate::i18n::tr("Herdr 活跃")),
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.sidebar_hidden = false;
                                            this.workspace.herdr_section_collapsed = false;
                                            this.refresh_herdr(cx);
                                            cx.notify();
                                        })),
                                )
                                .child(div().w(px(1.)).h(px(10.)).mx(px(4.)).bg(t.border_subtle))
                            })
                            .when_some(zoomed_font, |s, font_size| {
                                s.child(
                                    div()
                                        .id("status-zoom")
                                        .h(px(20.))
                                        .px(px(6.))
                                        .rounded(px(5.))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .hover(|h| h.bg(t.surface_hover))
                                        .text_size(px(11.))
                                        .text_color(t.accent)
                                        .child(match crate::i18n::current_locale() {
                                            crate::i18n::Locale::En => format!("Zoom {font_size:.0}px · Reset"),
                                            crate::i18n::Locale::ZhTw => format!("縮放 {font_size:.0}px · 重設"),
                                            crate::i18n::Locale::Ja => format!("ズーム {font_size:.0}px・リセット"),
                                            crate::i18n::Locale::ZhCn => format!("缩放 {font_size:.0}px · 复位"),
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.zoom_terminal(None, cx);
                                        })),
                                )
                                .child(div().w(px(1.)).h(px(10.)).mx(px(4.)).bg(t.border_subtle))
                            })
                            .when_some(memory_bytes, |s, bytes| {
                                let label = format_memory_label(bytes);
                                let (num_part, unit_part) = label
                                    .rsplit_once(' ')
                                    .map(|(n, u)| (n.to_owned(), u.to_owned()))
                                    .unwrap_or((label, String::new()));
                                let high = bytes >= 1_073_741_824;
                                let mem_tint: Hsla = if high { amber } else { t.info };
                                s.child(
                                    div()
                                        .id("status-memory")
                                        .h(px(20.))
                                        .px(px(6.))
                                        .rounded(px(5.))
                                        .flex()
                                        .items_center()
                                        .gap(px(5.))
                                        .cursor_pointer()
                                        .hover(|h| h.bg(t.surface_hover))
                                        .child(icon(Icon::Cpu, 11.5, mem_tint))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(3.))
                                                .font_family("Cascadia Mono")
                                                .text_size(px(11.))
                                                .child(
                                                    div()
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(if high {
                                                            amber
                                                        } else {
                                                            t.text_secondary
                                                        })
                                                        .child(num_part),
                                                )
                                                .when(!unit_part.is_empty(), |u| {
                                                    u.child(
                                                        div().text_color(t.muted).child(unit_part),
                                                    )
                                                }),
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.refresh_process_memory(cx);
                                            if let Some(b) = this.workspace.process_memory_bytes {
                                                let mb = b as f64 / 1_048_576.0;
                                                this.message(
                                                    Ok(format!("当前客户端内存占用：{mb:.1} MB")),
                                                    cx,
                                                );
                                            }
                                        })),
                                )
                            }),
                    ),
            )
            // Floating toast is rendered at the top AppView layer (above modals & backdrops).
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
                let find_right = 20. + if drawer_w > 0. { drawer_w + 14. } else { 0. };
                s.child(
                    div()
                        .id("terminal-find-bar")
                        .absolute()
                        .top(px(54.))
                        .right(px(find_right))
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
            .when_some(agents_popover, |s, popover| s.child(popover))
            .when_some(subagent_drawer, |s, drawer| s.child(drawer))
            .when_some(tab_menu, |s, menu| s.child(menu))
            .when_some(pane_menu, |s, menu| s.child(menu))
            .when_some(close_confirm_popover, |s, popover| s.child(popover))
            .into_any_element()
    }
}

fn shorten_display_path(path: &Path) -> String {
    let text = path.to_string_lossy().to_string();
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let home_str = PathBuf::from(home).to_string_lossy().to_string();
        let home_trimmed = home_str.trim_end_matches(['\\', '/']);
        if !home_trimmed.is_empty() && text.len() >= home_trimmed.len() {
            let prefix = text.get(..home_trimmed.len());
            let rest = text.get(home_trimmed.len()..);
            if let (Some(prefix), Some(rest)) = (prefix, rest) {
                let matches = if cfg!(windows) {
                    prefix.eq_ignore_ascii_case(home_trimmed)
                } else {
                    prefix == home_trimmed
                };
                if matches && (rest.is_empty() || rest.starts_with('\\') || rest.starts_with('/')) {
                    return format!("~{rest}");
                }
            }
        }
    }
    text
}

fn collect_layout_ids(
    node: &PaneNode,
    panes: &mut HashSet<PaneId>,
    splits: &mut HashSet<SplitId>,
) {
    match node {
        PaneNode::Leaf { pane_id, .. } => {
            panes.insert(*pane_id);
        }
        PaneNode::Split {
            split_id,
            first,
            second,
            ..
        } => {
            splits.insert(*split_id);
            collect_layout_ids(first, panes, splits);
            collect_layout_ids(second, panes, splits);
        }
    }
}

fn save_pane_node(
    node: &PaneNode,
    focused_pane: PaneId,
    leaf_index: &mut usize,
    focused_pane_index: &mut usize,
    read_tab: &mut impl FnMut(TabId) -> Option<SavedTab>,
) -> Option<SavedPaneNode> {
    match node {
        PaneNode::Leaf {
            pane_id,
            tabs,
            active_tab,
            ..
        } => {
            let saved = tabs
                .iter()
                .filter_map(|tab| read_tab(*tab).map(|saved| (*tab, saved)))
                .collect::<Vec<_>>();
            if saved.is_empty() && !tabs.is_empty() {
                return None;
            }
            if *pane_id == focused_pane {
                *focused_pane_index = *leaf_index;
            }
            *leaf_index += 1;
            let active_index = saved
                .iter()
                .position(|(id, _)| Some(*id) == *active_tab)
                .unwrap_or(0);
            Some(SavedPaneNode::Leaf {
                tabs: saved.into_iter().map(|(_, tab)| tab).collect(),
                active_index,
            })
        }
        PaneNode::Split {
            axis,
            ratio,
            first,
            second,
            ..
        } => match (
            save_pane_node(
                first,
                focused_pane,
                leaf_index,
                focused_pane_index,
                read_tab,
            ),
            save_pane_node(
                second,
                focused_pane,
                leaf_index,
                focused_pane_index,
                read_tab,
            ),
        ) {
            (Some(first), Some(second)) => Some(SavedPaneNode::Split {
                axis: match axis {
                    SplitAxis::Horizontal => SavedSplitAxis::Horizontal,
                    SplitAxis::Vertical => SavedSplitAxis::Vertical,
                },
                ratio: *ratio,
                first: Box::new(first),
                second: Box::new(second),
            }),
            (Some(node), None) | (None, Some(node)) => Some(node),
            (None, None) => None,
        },
    }
}

fn restore_pane_layout(
    root: &SavedPaneNode,
    focused_pane_index: usize,
    next_id: &mut u64,
) -> (LayoutManager, Vec<(PaneId, TabId, SavedTab)>) {
    fn allocate(next_id: &mut u64) -> u64 {
        let id = *next_id;
        *next_id += 1;
        id
    }
    fn build(
        layout: &mut LayoutManager,
        node: &SavedPaneNode,
        pane: PaneId,
        next_id: &mut u64,
        leaf_panes: &mut Vec<PaneId>,
        launches: &mut Vec<(PaneId, TabId, SavedTab)>,
    ) {
        match node {
            SavedPaneNode::Leaf { tabs, active_index } => {
                leaf_panes.push(pane);
                let mut ids = Vec::new();
                for saved in tabs {
                    let tab = TabId(allocate(next_id));
                    let _ = layout.open_tab_in_pane(pane, tab);
                    ids.push(tab);
                    launches.push((pane, tab, saved.clone()));
                }
                if let Some(tab) = ids.get((*active_index).min(ids.len().saturating_sub(1))) {
                    let _ = layout.activate_tab(*tab);
                }
            }
            SavedPaneNode::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let split = SplitId(allocate(next_id));
                let second_pane = PaneId(allocate(next_id));
                let axis = match axis {
                    SavedSplitAxis::Horizontal => SplitAxis::Horizontal,
                    SavedSplitAxis::Vertical => SplitAxis::Vertical,
                };
                let _ = layout.focus_pane(pane);
                let _ = layout.split_pane(axis, split, second_pane);
                let _ = layout.set_split_ratio(split, *ratio);
                build(layout, first, pane, next_id, leaf_panes, launches);
                build(layout, second, second_pane, next_id, leaf_panes, launches);
            }
        }
    }
    let pane = PaneId(allocate(next_id));
    let mut layout = LayoutManager::new(pane);
    let mut leaf_panes = Vec::new();
    let mut launches = Vec::new();
    build(&mut layout, root, pane, next_id, &mut leaf_panes, &mut launches);
    let target_focus = leaf_panes
        .get(focused_pane_index)
        .copied()
        .unwrap_or(pane);
    let _ = layout.focus_pane(target_focus);
    (layout, launches)
}

fn display_tab_title(project_name: Option<&str>, request_title: &str) -> String {
    if let Some(name) = project_name.map(str::trim).filter(|s| !s.is_empty()) {
        return name.to_string();
    }
    let fallback = request_title.trim();
    if !fallback.is_empty() {
        fallback.to_string()
    } else {
        "终端".to_string()
    }
}

fn aggregate_status_priority(status: AgentStatus) -> u8 {
    match status {
        AgentStatus::Attention => 4,
        AgentStatus::Running => 3,
        AgentStatus::Failed => 2,
        AgentStatus::Done => 1,
        AgentStatus::Idle => 0,
    }
}

fn drawer_tab_segment(
    id: &'static str,
    mark: Icon,
    label: &'static str,
    count: usize,
    active: bool,
    t: Theme,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(22.))
        .px(px(9.))
        .rounded(px(6.))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(5.))
        .bg(if active { t.surface } else { gpui::transparent_black() })
        .when(active, |style| style.border_1().border_color(t.border.opacity(0.85)))
        .text_color(if active { t.text } else { t.muted })
        .text_size(px(11.))
        .font_weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .hover(|style| style.text_color(t.text).bg(t.surface_hover))
        .on_click(on_click)
        .child(icon(mark, 12.5, if active { t.accent } else { t.muted }))
        .child(crate::i18n::tr(label))
        .when(count > 0, |element| {
            let badge_color: Hsla = if mark == Icon::Folder {
                rgb(0x38bdf8).into()
            } else {
                t.muted
            };
            element.child(
                div()
                    .px(px(4.5))
                    .rounded_full()
                    .bg(badge_color.opacity(0.14))
                    .text_size(px(9.))
                    .font_family("Cascadia Mono")
                    .text_color(badge_color)
                    .child(count.to_string()),
            )
        })
}

fn collect_pane_tabs(node: &PaneNode, out: &mut Vec<TabId>) {
    match node {
        PaneNode::Leaf { tabs, .. } => out.extend(tabs),
        PaneNode::Split { first, second, .. } => {
            collect_pane_tabs(first, out);
            collect_pane_tabs(second, out);
        }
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
    use super::{
        HerdrRestoreAction, TabDropZone, WorkspaceHost, build_restored_split_startup_cmd,
        collect_pane_tabs, display_tab_title, herdr_agent_matches_project, resolve_drop_zone,
        resolve_effective_cli_tool, resolve_herdr_restore_action, restore_pane_layout,
        right_drawer_bounds, save_pane_node,
    };
    use super::herdr_bridge::HerdrTerminalInfo;
    use cm_core::workspace_session::{
        SavedPaneNode, SavedSplitAxis, SavedTab, SavedWorkspaceTab, WorkspaceSessionSnapshot,
    };
    use cm_terminal::{DropEdge, PaneNode, SplitAxis, TabId};
    use gpui::{Bounds, point, px, size};

    fn saved_leaf(title: &str, shell_only: bool) -> SavedPaneNode {
        SavedPaneNode::Leaf {
            tabs: vec![SavedTab {
                project_id: (!shell_only).then(|| title.to_owned()),
                cwd: Some(format!("E:/Dev/{title}")),
                title: title.into(),
                shell_only,
                herdr_address: None,
                cli_tool: None,
                startup_cmd: None,
            }],
            active_index: 0,
        }
    }

    fn add_workspace(host: &mut WorkspaceHost) -> (super::WorkspaceGroupId, super::PaneId, TabId) {
        let (index, pane) = host.create_new_workspace_group();
        let tab = TabId(host.id());
        host.workspaces[index]
            .layout
            .open_tab_in_pane(pane, tab)
            .unwrap();
        (host.workspaces[index].id, pane, tab)
    }

    #[test]
    fn workspace_switching_keeps_split_trees_focus_and_maximize_independent() {
        let mut host = WorkspaceHost::default();
        assert!(host.workspaces.is_empty());
        assert_eq!(host.active(), None);
        let (first_id, _, first_tab) = add_workspace(&mut host);
        let first_index = host.active_workspace;
        let split_pane = host.split_active_pane(SplitAxis::Horizontal).unwrap();
        let second_tab = TabId(host.id());
        host.layout_mut()
            .open_tab_in_pane(split_pane, second_tab)
            .unwrap();
        host.set_maximized(Some(split_pane));
        let first_tree = host.layout().root().clone();
        let (other_id, _, other_tab) = add_workspace(&mut host);

        assert_eq!(host.active(), Some(other_tab));
        assert_eq!(host.layout().root().leaf_count(), 1);
        assert_eq!(host.maximized(), None);
        host.active_workspace = first_index;
        assert_eq!(host.current_group().unwrap().id, first_id);
        assert_eq!(host.active(), Some(second_tab));
        assert_eq!(host.layout().root(), &first_tree);
        assert_eq!(host.maximized(), Some(split_pane));
        assert_eq!(host.find_tab_group(first_tab), Some(first_index));
        assert_ne!(first_id, other_id);
    }

    #[test]
    fn broadcast_targets_stay_in_visible_active_splits_and_reset_after_collapse() {
        let mut host = WorkspaceHost::default();
        let (_, first_pane, first_tab) = add_workspace(&mut host);
        let hidden_tab = TabId(host.id());
        host.layout_mut().open_tab_in_pane(first_pane, hidden_tab).unwrap();
        host.layout_mut().activate_tab(first_tab).unwrap();
        let second_pane = host.split_active_pane(SplitAxis::Horizontal).unwrap();
        let second_tab = TabId(host.id());
        host.layout_mut().open_tab_in_pane(second_pane, second_tab).unwrap();
        host.current_group_mut().unwrap().broadcast_input = true;
        assert_eq!(host.broadcast_targets(second_tab), [first_tab]);
        assert!(host.broadcast_targets(first_tab).is_empty());
        assert!(host.broadcast_targets(hidden_tab).is_empty());

        let (_, _, other_workspace_tab) = add_workspace(&mut host);
        assert!(host.broadcast_targets(second_tab).is_empty());
        assert!(host.broadcast_targets(other_workspace_tab).is_empty());
        host.active_workspace = 0;
        assert_eq!(host.broadcast_targets(second_tab), [first_tab]);

        host.set_maximized(Some(second_pane));
        assert!(host.broadcast_targets(second_tab).is_empty());
        host.set_maximized(None);
        host.close_layout_tab(second_tab);
        assert_eq!(host.layout().root().leaf_count(), 1);
        assert!(!host.current_group().unwrap().broadcast_input);
        assert!(host.broadcast_targets(first_tab).is_empty());
    }

    #[test]
    fn live_herdr_restore_prefers_address_when_project_and_address_are_saved() {
        let saved = SavedTab {
            project_id: Some("agy-project".into()),
            cwd: Some("E:/Dev/agy-project".into()),
            title: "agy-project".into(),
            shell_only: false,
            herdr_address: Some("t22".into()),
            cli_tool: Some("agy".into()),
            startup_cmd: None,
        };
        let live = HerdrTerminalInfo {
            address: "t22".into(),
            agent: String::new(),
            cwd: Some("E:/Dev/agy-project".into()),
            state: "running".into(),
            status: None,
            turn: 0,
            where_label: None,
        };

        assert_eq!(
            resolve_herdr_restore_action(&saved, Some(&live), Some(("agy-project", true)), true, false),
            HerdrRestoreAction::Attach {
                address: "t22".into(),
                cwd: Some("E:/Dev/agy-project".into()),
                cli_tool: "agy".into(),
                project_id: "agy-project".into(),
                title: "agy-project".into(),
                shell_only: false,
                startup_cmd: None,
            }
        );

        let split_shell = SavedTab {
            project_id: Some("stale-project".into()),
            cwd: Some("E:/Dev/agy-project".into()),
            title: "agy-project".into(),
            shell_only: true,
            herdr_address: Some("t23".into()),
            cli_tool: Some("antigravity".into()),
            startup_cmd: Some("agy --conversation=conv-23".into()),
        };
        let split_live = HerdrTerminalInfo {
            address: "t23".into(),
            agent: "antigravity".into(),
            cwd: Some("E:/Dev/agy-project".into()),
            state: "running".into(),
            status: None,
            turn: 0,
            where_label: None,
        };
        assert_eq!(
            resolve_herdr_restore_action(
                &split_shell,
                Some(&split_live),
                Some(("stale-project", false)),
                true,
                false,
            ),
            HerdrRestoreAction::Attach {
                address: "t23".into(),
                cwd: Some("E:/Dev/agy-project".into()),
                cli_tool: "antigravity".into(),
                project_id: String::new(),
                title: "agy-project".into(),
                shell_only: true,
                startup_cmd: Some("agy --conversation=conv-23".into()),
            }
        );
    }

    #[test]
    fn resolve_effective_cli_tool_prefers_session_agent_over_project_default() {
        assert_eq!(
            resolve_effective_cli_tool(" codex ", Some("agy"), None, false),
            "codex"
        );
        assert_eq!(
            resolve_effective_cli_tool("", Some("agy"), Some("t1x"), false),
            ""
        );
        assert_eq!(
            resolve_effective_cli_tool("", Some("agy"), None, true),
            ""
        );
        assert_eq!(
            resolve_effective_cli_tool("", Some(" agy "), None, false),
            "agy"
        );
    }

    #[test]
    fn dead_herdr_restore_preserves_herdr_mode_and_prevents_duplicate_project_locks() {
        let saved = SavedTab {
            project_id: Some("project-1".into()),
            cwd: Some("E:/Dev/project-1".into()),
            title: "project-1".into(),
            shell_only: false,
            herdr_address: Some("expired".into()),
            cli_tool: Some("codex".into()),
            startup_cmd: None,
        };
        // Even when the project's static `use_herdr` flag is false (launched via context menu),
        // restoring an expired Herdr session after reboot keeps Herdr orchestration mode.
        assert_eq!(
            resolve_herdr_restore_action(&saved, None, Some(("project-1", false)), true, false),
            HerdrRestoreAction::Project {
                project_id: "project-1".into(),
                use_herdr: true,
            }
        );
        // When herdr-core is unavailable, gracefully fall back to an embedded project terminal.
        assert_eq!(
            resolve_herdr_restore_action(&saved, None, Some(("project-1", true)), false, false),
            HerdrRestoreAction::Project {
                project_id: "project-1".into(),
                use_herdr: false,
            }
        );
        // Duplicate project reference in a legacy snapshot must degrade to a companion Herdr shell
        // rather than launching a second conflicting `codex resume` against the same conversation.
        assert_eq!(
            resolve_herdr_restore_action(&saved, None, Some(("project-1", false)), true, true),
            HerdrRestoreAction::Shell { use_herdr: true }
        );
        // A companion Herdr split shell restores as a Herdr shell (never as the sibling project).
        let split_shell = SavedTab {
            shell_only: true,
            ..saved.clone()
        };
        assert_eq!(
            resolve_herdr_restore_action(&split_shell, None, Some(("project-1", false)), true, false),
            HerdrRestoreAction::Shell { use_herdr: true }
        );
        // Deleted project with expired Herdr address restores as a Herdr shell when available,
        // or a local shell otherwise.
        assert_eq!(
            resolve_herdr_restore_action(&saved, None, None, true, false),
            HerdrRestoreAction::Shell { use_herdr: true }
        );
        assert_eq!(
            resolve_herdr_restore_action(&saved, None, None, false, false),
            HerdrRestoreAction::Shell { use_herdr: false }
        );
    }

    #[test]
    fn herdr_agent_matching_distinguishes_shells_and_cli_aliases() {
        assert!(herdr_agent_matches_project("antigravity", "agy"));
        assert!(herdr_agent_matches_project("codex", "codex"));
        assert!(herdr_agent_matches_project("claude-code", "claude"));
        assert!(!herdr_agent_matches_project("antigravity", "codex"));
        assert!(!herdr_agent_matches_project("pwsh.exe", "codex"));
        assert!(!herdr_agent_matches_project("pwsh.exe", ""));
        assert!(!herdr_agent_matches_project("", "codex"));
    }

    #[test]
    fn restored_split_startup_cmd_synthesizes_resume_commands_and_falls_back_cleanly() {
        // Discovered session ID upgrades bare agent launches into resume commands.
        assert_eq!(
            build_restored_split_startup_cmd(Some("codex"), "codex", Some("01a2-codex")).as_deref(),
            Some("codex --no-daemon resume 01a2-codex")
        );
        assert_eq!(
            build_restored_split_startup_cmd(
                Some("codex --dangerously-bypass-approvals-and-sandbox"),
                "codex",
                Some("01a2-codex"),
            )
            .as_deref(),
            Some("codex --no-daemon resume --dangerously-bypass-approvals-and-sandbox 01a2-codex")
        );
        assert_eq!(
            build_restored_split_startup_cmd(
                Some("claude --dangerously-skip-permissions"),
                "claude",
                Some("bf39-claude"),
            )
            .as_deref(),
            Some("claude --dangerously-skip-permissions --resume bf39-claude")
        );
        assert_eq!(
            build_restored_split_startup_cmd(Some("agy"), "antigravity", Some("b66a-agy"))
                .as_deref(),
            Some("agy --conversation=b66a-agy")
        );
        // Existing explicit resume commands are preserved without duplicating flags.
        assert_eq!(
            build_restored_split_startup_cmd(
                Some("codex resume 01a2-explicit"),
                "codex",
                Some("01a2-other"),
            )
            .as_deref(),
            Some("codex --no-daemon resume 01a2-explicit")
        );
        // Attached Herdr panes without typed command still synthesize from live `cli_tool` + ID.
        assert_eq!(
            build_restored_split_startup_cmd(None, "claude-code", Some("bf39-claude")).as_deref(),
            Some("claude --resume bf39-claude")
        );
        assert_eq!(
            build_restored_split_startup_cmd(None, "codex", None).as_deref(),
            Some("codex --no-daemon")
        );
        assert_eq!(
            build_restored_split_startup_cmd(None, "antigravity", Some("b66a-agy")).as_deref(),
            Some("agy --conversation=b66a-agy")
        );
        assert_eq!(
            build_restored_split_startup_cmd(None, "hermes", None).as_deref(),
            Some("hermes")
        );
        // Plain shells remain empty shells.
        assert_eq!(build_restored_split_startup_cmd(None, "pwsh.exe", None), None);
        assert_eq!(build_restored_split_startup_cmd(None, "", None), None);
    }

    #[test]
    fn moving_a_workspace_tab_to_each_edge_collapses_only_the_source_group() {
        for edge in [
            DropEdge::Left,
            DropEdge::Right,
            DropEdge::Top,
            DropEdge::Bottom,
        ] {
            let mut host = WorkspaceHost::default();
            let (source_id, _, source_tab) = add_workspace(&mut host);
            let (target_id, target_pane, target_tab) = add_workspace(&mut host);
            assert!(host.move_tab_to_edge(source_tab, target_pane, edge));

            assert_eq!(host.workspaces.len(), 1);
            assert_eq!(host.current_group().unwrap().id, target_id);
            assert!(!host.workspaces.iter().any(|group| group.id == source_id));
            assert_eq!(host.layout().root().tab_count(), 2);
            assert_eq!(host.layout().root().leaf_count(), 2);
            assert_eq!(host.active(), Some(source_tab));
            assert_eq!(host.find_tab_group(target_tab), Some(0));
            let PaneNode::Split {
                axis,
                first,
                second,
                ..
            } = host.layout().root()
            else {
                panic!("missing split for {edge:?}");
            };
            assert_eq!(*axis, edge.axis());
            let placed = if edge.place_first() { first } else { second };
            assert!(placed.find_tab(source_tab).is_some());
        }
    }

    #[test]
    fn moving_one_tab_from_a_split_preserves_the_remaining_workspace() {
        let mut host = WorkspaceHost::default();
        let (source_id, _, retained_tab) = add_workspace(&mut host);
        let source_pane = host.split_active_pane(SplitAxis::Vertical).unwrap();
        let moved_tab = TabId(host.id());
        host.layout_mut()
            .open_tab_in_pane(source_pane, moved_tab)
            .unwrap();
        host.set_maximized(Some(source_pane));
        let (target_id, target_pane, _) = add_workspace(&mut host);
        assert!(host.move_tab_to_edge(moved_tab, target_pane, DropEdge::Right));
        assert_eq!(host.workspaces.len(), 2);
        assert_eq!(host.workspaces[0].id, source_id);
        assert_eq!(host.workspaces[0].layout.root().leaf_count(), 1);
        assert!(
            host.workspaces[0]
                .layout
                .root()
                .find_tab(retained_tab)
                .is_some()
        );
        assert_eq!(host.workspaces[0].maximized, None);
        assert_eq!(host.current_group().unwrap().id, target_id);
    }

    #[test]
    fn closing_tabs_removes_empty_groups_and_preserves_the_active_group_identity() {
        let mut host = WorkspaceHost::default();
        let (_, _, first_tab) = add_workspace(&mut host);
        let (second_id, _, second_tab) = add_workspace(&mut host);
        let (third_id, _, third_tab) = add_workspace(&mut host);
        host.active_workspace = 1;
        host.close_layout_tab(first_tab);
        assert_eq!(host.active_workspace, 0);
        assert_eq!(host.current_group().unwrap().id, second_id);
        host.close_layout_tab(second_tab);
        assert_eq!(host.current_group().unwrap().id, third_id);
        host.close_layout_tab(third_tab);
        assert!(host.workspaces.is_empty());
        assert_eq!(host.active_workspace, 0);
        assert_eq!(host.active(), None);
        host.close_layout_tab(third_tab);
    }

    #[test]
    fn workspace_reordering_in_both_directions_preserves_active_focus_and_tree() {
        let mut host = WorkspaceHost::default();
        let (first, _, _) = add_workspace(&mut host);
        let (second, _, second_tab) = add_workspace(&mut host);
        let (third, _, _) = add_workspace(&mut host);
        host.active_workspace = 1;
        let tree = host.layout().root().clone();
        host.reorder_group(first, third);
        assert_eq!(
            host.workspaces
                .iter()
                .map(|group| group.id)
                .collect::<Vec<_>>(),
            [second, third, first]
        );
        assert_eq!(host.active(), Some(second_tab));
        host.reorder_group(first, second);
        assert_eq!(
            host.workspaces
                .iter()
                .map(|group| group.id)
                .collect::<Vec<_>>(),
            [first, second, third]
        );
        assert_eq!(host.current_group().unwrap().id, second);
        assert_eq!(host.layout().root(), &tree);
    }

    #[test]
    fn v2_workspace_layout_restore_round_trips_every_tree_focus_and_shell_flag() {
        let nested = SavedPaneNode::Split {
            axis: SavedSplitAxis::Horizontal,
            ratio: 0.61,
            first: Box::new(saved_leaf("clideck", false)),
            second: Box::new(SavedPaneNode::Split {
                axis: SavedSplitAxis::Vertical,
                ratio: 0.37,
                first: Box::new(saved_leaf("Shell", true)),
                second: Box::new(SavedPaneNode::Leaf {
                    tabs: Vec::new(),
                    active_index: 0,
                }),
            }),
        };
        let snapshot = WorkspaceSessionSnapshot::new_v2(
            vec![
                SavedWorkspaceTab {
                    root: nested,
                    focused_pane_index: 2,
                },
                SavedWorkspaceTab {
                    root: saved_leaf("大论文整理-第四章", false),
                    focused_pane_index: 0,
                },
            ],
            1,
            true,
        );
        let mut host = WorkspaceHost::default();
        let launches = host.restore_session_layouts(&snapshot);
        assert_eq!(launches.len(), 3);
        assert_eq!(host.workspaces.len(), 2);
        assert_eq!(host.active_workspace, 1);
        let mut ids = Vec::new();
        for group in &host.workspaces {
            collect_pane_tabs(group.layout.root(), &mut ids);
        }
        let unique = ids.iter().collect::<std::collections::HashSet<_>>();
        assert_eq!(ids.len(), unique.len());
        let rebuilt = host
            .session_snapshot(snapshot.sidebar_hidden, &mut |tab| {
                host.pending_restore_tabs.get(&tab).cloned()
            })
            .unwrap();
        assert_eq!(rebuilt.workspaces, snapshot.workspaces);
        assert_eq!(rebuilt.active_workspace_index, 1);
        assert!(rebuilt.sidebar_hidden);
        assert!(rebuilt.root.is_none());
        assert_eq!(rebuilt.version, 2);
    }

    #[test]
    fn migrated_v1_layout_restores_as_one_workspace_and_saves_v2() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("session.json");
        let legacy = serde_json::json!({
            "version": 1,
            "saved_at": "before",
            "focused_pane_index": 1,
            "root": {
                "kind": "split", "axis": "horizontal", "ratio": 0.62,
                "first": saved_leaf("A", false), "second": saved_leaf("B", true)
            }
        });
        std::fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        let snapshot = WorkspaceSessionSnapshot::load(&path).unwrap();
        let mut host = WorkspaceHost::default();
        host.restore_session_layouts(&snapshot);
        assert_eq!(host.workspaces.len(), 1);
        let rebuilt = host
            .session_snapshot(false, &mut |tab| {
                host.pending_restore_tabs.get(&tab).cloned()
            })
            .unwrap();
        assert_eq!(rebuilt.workspaces, snapshot.workspaces);
        assert_eq!(rebuilt.workspaces[0].focused_pane_index, 1);
        assert_eq!(rebuilt.version, 2);
    }

    #[test]
    fn pane_layout_snapshot_round_trips_splits_ratios_and_active_tabs() {
        let saved = SavedPaneNode::Split {
            axis: SavedSplitAxis::Horizontal,
            ratio: 0.65,
            first: Box::new(SavedPaneNode::Leaf {
                tabs: vec![
                    SavedTab {
                        project_id: Some("p1".into()),
                        cwd: Some("E:/Dev/a".into()),
                        title: "项目A".into(),
                        shell_only: false,
                        herdr_address: None,
                        cli_tool: None,
                        startup_cmd: None,
                    },
                    SavedTab {
                        project_id: Some("p2".into()),
                        cwd: Some("E:/Dev/b".into()),
                        title: "项目B".into(),
                        shell_only: false,
                        herdr_address: None,
                        cli_tool: None,
                        startup_cmd: None,
                    },
                ],
                active_index: 1,
            }),
            second: Box::new(SavedPaneNode::Leaf {
                tabs: vec![SavedTab {
                    project_id: None,
                    cwd: Some("E:/Dev/c".into()),
                    title: "Shell".into(),
                    shell_only: true,
                    herdr_address: None,
                    cli_tool: None,
                    startup_cmd: None,
                }],
                active_index: 0,
            }),
        };
        let mut next_id = 10;
        let (layout, launches) = restore_pane_layout(&saved, 1, &mut next_id);
        assert_eq!(layout.root().leaf_count(), 2);
        assert_eq!(launches.len(), 3);
        let by_tab: std::collections::HashMap<_, _> = launches
            .iter()
            .map(|(_, tab, info)| (*tab, info.clone()))
            .collect();
        let mut leaf_index = 0;
        let mut focused_index = 0;
        let rebuilt = save_pane_node(
            layout.root(),
            layout.focused_pane(),
            &mut leaf_index,
            &mut focused_index,
            &mut |tab| by_tab.get(&tab).cloned(),
        )
        .unwrap();
        assert_eq!(rebuilt, saved);
        assert_eq!(focused_index, 1);
        assert!(matches!(
            layout.root(),
            cm_terminal::PaneNode::Split {
                axis: SplitAxis::Horizontal,
                ratio,
                ..
            } if (*ratio - 0.65).abs() < 0.001
        ));
    }

    #[test]
    fn right_drawer_bounds_preserves_center_terminal_space_across_viewports() {
        let (min_tree, max_tree) = right_drawer_bounds(1600.0, 264.0, false);
        assert_eq!(min_tree, 250.0);
        assert_eq!(max_tree, 992.0);

        let (min_prev, max_prev) = right_drawer_bounds(1200.0, 264.0, true);
        assert_eq!(min_prev, 320.0);
        assert_eq!(max_prev, 596.0);

        let (narrow_min, narrow_max) = right_drawer_bounds(820.0, 264.0, true);
        assert_eq!(narrow_min, 320.0);
        assert_eq!(narrow_max, 320.0);
    }

    #[test]
    fn tab_title_always_prefers_custom_project_name_over_session_title() {
        assert_eq!(
            display_tab_title(Some("润色综述和专著"), "Codex CLI"),
            "润色综述和专著"
        );
        assert_eq!(
            display_tab_title(Some("  大论文整理-第四章  "), "Shell"),
            "大论文整理-第四章"
        );
        assert_eq!(display_tab_title(None, "Shell"), "Shell");
        assert_eq!(
            display_tab_title(Some(""), "antigravity · cli-managerv2"),
            "antigravity · cli-managerv2"
        );
        assert_eq!(display_tab_title(None, "   "), "终端");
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

    #[test]
    fn detach_pane_and_unsplit_restore_split_panes_to_independent_tabs() {
        let mut host = WorkspaceHost::default();
        let (group_id, _pane_a, _tab_a) = add_workspace(&mut host);
        let pane_b = host.split_active_pane(SplitAxis::Horizontal).unwrap();
        let tab_b = TabId(host.id());
        host.layout_mut().open_tab_in_pane(pane_b, tab_b).unwrap();
        let pane_c = host.split_active_pane(SplitAxis::Vertical).unwrap();
        let tab_c = TabId(host.id());
        host.layout_mut().open_tab_in_pane(pane_c, tab_c).unwrap();
        assert_eq!(host.workspaces.len(), 1);
        assert_eq!(host.workspaces[0].layout.root().leaf_count(), 3);

        // Detach a single pane to a standalone workspace tab
        let detached = host.detach_pane_to_new_workspace(pane_c);
        assert!(detached.is_some());
        assert_ne!(detached.unwrap(), group_id);
        assert_eq!(host.workspaces.len(), 2);
        assert_eq!(host.active_workspace, 1);
        assert_eq!(host.workspaces[0].layout.root().leaf_count(), 2);
        assert_eq!(host.workspaces[1].layout.root().leaf_count(), 1);
        assert_eq!(host.active(), Some(tab_c));

        // Unsplit remaining 2-pane workspace back into individual tabs
        let restored = host.unsplit_workspace_to_tabs(0);
        assert_eq!(restored, 2);
        assert_eq!(host.workspaces.len(), 3);
        assert!(host.workspaces.iter().all(|g| g.layout.root().leaf_count() == 1));
    }
}
