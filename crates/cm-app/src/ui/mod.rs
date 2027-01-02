pub(crate) mod components;
pub(crate) mod icons;
pub(crate) mod theme;
mod titlebar;

use crate::{
    modals::{CloseChoice, CloseConfirmState, Dropdown, Modal},
    state::{AppState, ItemId, PathInfo},
    workspace::{OpenEmbeddedTerminal, WorkspaceHost},
};
use cm_core::{db::Database, git_head::read_git_branch, settings::OpenMode};
use cm_pty::{
    external::{launch_external_console, launch_windows_terminal},
    shell::{ShellInfo, apply_shell_history_isolation, build_shell_launch, detect_shells},
};
use components::text_input::TextInput;
use gpui::{
    App, Context, Entity, FocusHandle, KeyBinding, Pixels, Point, Subscription, Window, actions,
    div, prelude::*, px, rgba,
};
use std::{
    cell::Cell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};
use theme::{Theme, ui_font};

actions!(
    app,
    [
        OpenPalette,
        OpenSnippets,
        NewProject,
        NewGroup,
        OpenSettings,
        QuitApp,
        Escape,
        Confirm,
        ConfirmExternal,
        Up,
        Down,
        Tab,
        PreviousTab
    ]
);

pub(crate) fn bind_keys(cx: &mut App) {
    components::text_input::bind_keys(cx);
    crate::workspace::bind_keys(cx);
    cx.bind_keys([
        KeyBinding::new("ctrl-p", OpenPalette, None),
        KeyBinding::new("ctrl-shift-p", OpenSnippets, None),
        KeyBinding::new("ctrl-n", NewProject, None),
        KeyBinding::new("ctrl-shift-n", NewGroup, None),
        KeyBinding::new("ctrl-,", OpenSettings, None),
        KeyBinding::new("ctrl-shift-q", QuitApp, None),
        KeyBinding::new("escape", Escape, Some("!Terminal")),
        KeyBinding::new("enter", Confirm, Some("!Terminal")),
        KeyBinding::new("shift-enter", ConfirmExternal, Some("!Terminal")),
        KeyBinding::new("up", Up, Some("!Terminal")),
        KeyBinding::new("down", Down, Some("!Terminal")),
        KeyBinding::new("tab", Tab, Some("!Terminal")),
        KeyBinding::new("shift-tab", PreviousTab, Some("!Terminal")),
    ]);
}

pub(crate) fn open_external_target(target: &str) -> Result<(), String> {
    let trimmed = target.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return Err("无效的目标链接或路径".into());
    }
    let is_web_url = trimmed.starts_with("http://") || trimmed.starts_with("https://");
    if !is_web_url && !Path::new(trimmed).exists() {
        return Err(format!("路径不存在：{trimmed}"));
    }
    #[cfg(windows)]
    {
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn ShellExecuteW(
                hwnd: isize,
                operation: *const u16,
                file: *const u16,
                parameters: *const u16,
                directory: *const u16,
                show_cmd: i32,
            ) -> isize;
        }
        const SW_SHOWNORMAL: i32 = 1;
        let op: Vec<u16> = "open\0".encode_utf16().collect();
        let target_w: Vec<u16> = trimmed.encode_utf16().chain(std::iter::once(0)).collect();
        let rc = unsafe {
            ShellExecuteW(
                0,
                op.as_ptr(),
                target_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if rc <= 32 {
            return Err(format!("无法打开目标（Win32 错误码 {rc}）"));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

pub(crate) struct ContextMenu {
    pub item: ItemId,
    pub position: Point<Pixels>,
}

pub(crate) struct AppView {
    pub state: AppState,
    pub focus: FocusHandle,
    pub search: Entity<TextInput>,
    pub palette_search: Entity<TextInput>,
    pub palette_index: usize,
    pub palette_scroll: gpui::ScrollHandle,
    pub modal: Option<Modal>,
    pub dropdown: Option<Dropdown>,
    pub select_bounds: Rc<
        std::cell::RefCell<
            std::collections::HashMap<crate::modals::SelectTarget, gpui::Bounds<Pixels>>,
        >,
    >,
    pub menu: Option<ContextMenu>,
    pub notice: Option<(String, bool)>,
    pub notice_seq: u64,
    pub shells: Vec<ShellInfo>,
    pub system_fonts: Vec<String>,
    pub busy: bool,
    pub force_quit: bool,
    pub update_state: crate::updater::UpdateState,
    pub update_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub sidebar_hidden: bool,
    pub last_dark_palette: String,
    pub last_light_palette: String,
    pub resizing: bool,
    pub resize_start: f32,
    pub right_resizing: bool,
    pub right_resize_start_x: f32,
    pub right_resize_start_w: f32,
    pub herdr_panel_height: f32,
    pub herdr_resizing: bool,
    pub herdr_resize_start_y: f32,
    pub herdr_resize_start_h: f32,
    pub workspace: WorkspaceHost,
    pub form_subscriptions: Vec<Subscription>,
    _subscriptions: Vec<Subscription>,
    pub(crate) smoke_test_ms: Option<u32>,
    pub(crate) is_smoke_test: bool,
    smoke_completed: Rc<Cell<bool>>,
}

impl AppView {
    pub fn new(
        state: AppState,
        smoke_test_ms: Option<u32>,
        smoke_completed: Rc<Cell<bool>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let t = Theme::from_settings(&state.settings);
        let search = cx.new(|cx| TextInput::new_borderless("", "搜索项目…", t, cx));
        let palette_search =
            cx.new(|cx| TextInput::new_borderless("", "搜索项目或快捷动作…", t, cx));
        let mut subscriptions = vec![
            cx.observe(&search, |_, _, cx| cx.notify()),
            cx.observe(&palette_search, |this, _, cx| {
                this.palette_index = 0;
                cx.notify();
            }),
        ];
        if smoke_test_ms.is_some() {
            subscriptions.push(cx.observe_keystrokes(|_, event, _, _| {
                eprintln!(
                    "M3_KEY stroke={} action={}",
                    event.keystroke.unparse(),
                    event
                        .action
                        .as_ref()
                        .map(|action| action.name())
                        .unwrap_or("none")
                );
            }));
        }
        let focus = cx.focus_handle();
        window.focus(&focus);
        crate::win_ime::install_on_current_window();
        window.on_next_frame(|_, _| {
            crate::win_ime::install_on_current_window();
        });
        let sizing_exit_rx = crate::win_ime::subscribe_window_sizing_exit();
        cx.spawn(async move |this, cx| {
            while sizing_exit_rx.recv().await.is_ok() {
                while sizing_exit_rx.try_recv().is_ok() {}
                if this
                    .update(cx, |this, cx| {
                        this.notify_visible_terminals(cx);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        subscriptions.push(cx.on_app_quit(|this, cx| {
            this.shutdown_terminals(cx);
            async {}
        }));
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let allow_close = this
                .update(cx, |this, cx| {
                    if this.force_quit
                        || this.smoke_test_ms.is_some()
                        || crate::win_ime::is_system_shutdown_requested()
                    {
                        this.shutdown_terminals(cx);
                        return true;
                    }
                    let terminal_count = this.running_terminal_count(cx);
                    let active_agents = this.active_running_agent_count(cx);
                    match this.state.settings.close_action.as_str() {
                        "minimize" => {
                            window.minimize_window();
                            this.message(
                                Ok("已最小化到任务栏（按 Ctrl+Shift+Q 可彻底退出）".into()),
                                cx,
                            );
                            cx.notify();
                            false
                        }
                        "exit" => {
                            if active_agents > 0 {
                                this.open_modal_with_focus(
                                    Modal::ConfirmClose(CloseConfirmState {
                                        terminal_count,
                                        running_agents: active_agents,
                                        choice: CloseChoice::Exit,
                                        remember: false,
                                    }),
                                    cx,
                                );
                                return false;
                            }
                            this.shutdown_terminals(cx);
                            true
                        }
                        _ => {
                            // Default "ask": CLI-Manager style anti-accidental-close confirmation.
                            this.open_modal_with_focus(
                                Modal::ConfirmClose(CloseConfirmState {
                                    terminal_count,
                                    running_agents: active_agents,
                                    choice: CloseChoice::Minimize,
                                    remember: false,
                                }),
                                cx,
                            );
                            false
                        }
                    }
                })
                .unwrap_or(true);
            allow_close
        });
        let system_fonts = window.text_system().all_font_names();
        let saved_session = cm_core::workspace_session::WorkspaceSessionSnapshot::load(
            state.paths.session_path(),
        );
        let initial_palette = state.settings.palette.clone();
        let initial_is_light = cm_core::settings::AppSettings::palette_is_light(&initial_palette);
        let mut view = Self {
            state,
            focus,
            search,
            palette_search,
            palette_index: 0,
            palette_scroll: gpui::ScrollHandle::new(),
            modal: None,
            dropdown: None,
            select_bounds: Rc::new(std::cell::RefCell::new(std::collections::HashMap::new())),
            menu: None,
            notice: None,
            notice_seq: 0,
            shells: Vec::new(),
            system_fonts,
            busy: false,
            force_quit: false,
            update_state: crate::updater::UpdateState::Idle,
            update_cancel: None,
            sidebar_hidden: false,
            last_dark_palette: if initial_is_light {
                "terminal-emerald".into()
            } else {
                initial_palette.clone()
            },
            last_light_palette: if initial_is_light {
                initial_palette
            } else {
                "emerald-mist".into()
            },
            resizing: false,
            resize_start: 0.,
            right_resizing: false,
            right_resize_start_x: 0.,
            right_resize_start_w: 308.,
            herdr_panel_height: crate::sidebar::HERDR_PANEL_DEFAULT_H,
            herdr_resizing: false,
            herdr_resize_start_y: 0.,
            herdr_resize_start_h: crate::sidebar::HERDR_PANEL_DEFAULT_H,
            workspace: WorkspaceHost::default(),
            form_subscriptions: Vec::new(),
            _subscriptions: subscriptions,
            smoke_test_ms,
            is_smoke_test: smoke_test_ms.is_some(),
            smoke_completed,
        };
        view.workspace.saved_session = saved_session;
        if !view.state.startup_warnings.is_empty() {
            let summary = view.state.startup_warnings.join(" | ");
            view.message(Err(summary), cx);
        }
        view.start_agent_hook_server(cx);
        view.init_herdr(cx);
        let cleanup_clipboard_dir = view.state.paths.clipboard_dir();
        cx.background_executor()
            .spawn(async move {
                crate::workspace::clipboard_media::prune_clipboard_dir(
                    &cleanup_clipboard_dir,
                    crate::workspace::clipboard_media::MAX_CLIPBOARD_FILES,
                    crate::workspace::clipboard_media::CLIPBOARD_FILE_TTL,
                );
            })
            .detach();
        let worker = cx.background_executor().spawn(async { detect_shells() });
        cx.spawn(async move |this, cx| {
            let shells = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.shells = shells;
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(15))
                    .await;
                if this.update(cx, |this, cx| this.refresh_health(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        if smoke_test_ms.is_none() {
            if view.state.settings.auto_restore_workspace && view.workspace.saved_session.is_some() {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(120)).await;
                    let _ = this.update(cx, |this, cx| this.restore_saved_workspace(cx));
                })
                .detach();
            }
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let _ = this.update(cx, |this, cx| {
                    this.check_for_updates(false, cx);
                });
            })
            .detach();
            // Lightweight on-demand Herdr Core status watcher (zero wake-up if stopped; skips if absent).
            cx.spawn(async move |this, cx| {
                let mut tick: u64 = 0;
                loop {
                    cx.background_executor().timer(Duration::from_secs(3)).await;
                    tick = tick.wrapping_add(1);
                    let keep_going = this
                        .update(cx, |this, cx| {
                            if tick % 2 == 0 {
                                this.refresh_process_memory(cx);
                            }
                            if this.workspace.herdr_bin.is_none() {
                                return;
                            }
                            let active = this.workspace.herdr_server.running
                                || this.has_herdr_tabs(cx);
                            if active || tick % 6 == 0 {
                                this.refresh_herdr(cx);
                            }
                        })
                        .is_ok();
                    if !keep_going {
                        break;
                    }
                }
            })
            .detach();
        }
        view
    }

    pub fn check_for_updates(&mut self, manual: bool, cx: &mut Context<Self>) {
        if matches!(
            self.update_state,
            crate::updater::UpdateState::Checking
                | crate::updater::UpdateState::Downloading { .. }
                | crate::updater::UpdateState::ReadyToInstall { .. }
        ) {
            if manual
                && matches!(
                    self.update_state,
                    crate::updater::UpdateState::Downloading { .. }
                        | crate::updater::UpdateState::ReadyToInstall { .. }
                )
            {
                self.open_modal_with_focus(Modal::Update, cx);
            }
            return;
        }
        self.update_state = crate::updater::UpdateState::Checking;
        cx.notify();
        let worker = cx
            .background_executor()
            .spawn(async { crate::updater::check_latest_release() });
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Some(info)) => {
                        let ver = info.version.clone();
                        this.update_state = crate::updater::UpdateState::Available(info);
                        if manual {
                            this.open_modal_with_focus(Modal::Update, cx);
                        } else {
                            this.message(Ok(format!("发现新版本 v{ver}，点击右下角可查看更新")), cx);
                        }
                    }
                    Ok(None) => {
                        this.update_state = crate::updater::UpdateState::UpToDate;
                        if manual {
                            this.message(
                                Ok(format!(
                                    "当前已是最新版本 v{}",
                                    crate::updater::CURRENT_VERSION
                                )),
                                cx,
                            );
                        }
                    }
                    Err(err) => {
                        if manual {
                            this.update_state = crate::updater::UpdateState::Error(err.clone());
                            this.message(Err(err), cx);
                        } else {
                            this.update_state = crate::updater::UpdateState::Idle;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn start_download_update(&mut self, cx: &mut Context<Self>) {
        let info = match &self.update_state {
            crate::updater::UpdateState::Available(info) => info.clone(),
            _ => return,
        };
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.update_cancel = Some(cancel.clone());
        let initial_progress = crate::updater::DownloadProgress {
            downloaded_bytes: 0,
            total_bytes: info.installer_size,
            speed_bps: 0,
        };
        self.update_state = crate::updater::UpdateState::Downloading {
            info: info.clone(),
            progress: initial_progress,
        };
        cx.notify();

        let (tx, rx) = async_channel::bounded::<crate::updater::DownloadProgress>(8);
        cx.spawn(async move |this, cx| {
            while let Ok(progress) = rx.recv().await {
                if this
                    .update(cx, |this, cx| {
                        if let crate::updater::UpdateState::Downloading {
                            progress: current, ..
                        } = &mut this.update_state
                        {
                            *current = progress;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        let dl_info = info.clone();
        let worker = cx.background_executor().spawn(async move {
            crate::updater::download_installer_with_progress(&dl_info, cancel, tx)
        });
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.update_cancel = None;
                match result {
                    Ok(installer_path) => {
                        let ver = info.version.clone();
                        this.update_state = crate::updater::UpdateState::ReadyToInstall {
                            info,
                            installer_path,
                        };
                        this.message(
                            Ok(format!("CliDeck v{ver} 安装包已下载完成，请确认后安装")),
                            cx,
                        );
                        cx.notify();
                    }
                    Err(err) => {
                        this.update_state = crate::updater::UpdateState::Available(info);
                        this.message(Err(err), cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn cancel_download_update(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = &self.update_cancel {
            cancel.store(true, std::sync::atomic::Ordering::Release);
            self.message(Ok("正在取消下载…".into()), cx);
        }
    }

    pub fn install_downloaded_update(&mut self, cx: &mut Context<Self>) {
        let (info, path) = match &self.update_state {
            crate::updater::UpdateState::ReadyToInstall {
                info,
                installer_path,
            } => (info.clone(), installer_path.clone()),
            _ => return,
        };
        match crate::updater::launch_installer(&path) {
            Ok(()) => {
                self.force_quit = true;
                self.shutdown_terminals(cx);
                cx.quit();
            }
            Err(err) => {
                self.update_state = crate::updater::UpdateState::Available(info);
                self.message(Err(err), cx);
                cx.notify();
            }
        }
    }
    pub fn request_quit(&mut self, cx: &mut Context<Self>) {
        let terminal_count = self.running_terminal_count(cx);
        let active_agents = self.active_running_agent_count(cx);
        if terminal_count == 0 && active_agents == 0 {
            self.force_quit = true;
            self.shutdown_terminals(cx);
            cx.quit();
            return;
        }
        self.open_modal_with_focus(
            Modal::ConfirmClose(CloseConfirmState {
                terminal_count,
                running_agents: active_agents,
                choice: CloseChoice::Exit,
                remember: false,
            }),
            cx,
        );
    }

    pub(crate) fn open_modal_with_focus(&mut self, modal: Modal, cx: &mut Context<Self>) {
        self.cleanup_uncommitted_settings_drafts();
        self.modal = Some(modal);
        self.dropdown = None;
        self.menu = None;
        self.workspace.herdr_menu = None;
        self.workspace.herdr_group_menu = None;
        self.workspace.pane_menu = None;
        self.workspace.tab_menu = None;
        self.workspace.close_confirm = None;
        self.workspace.agents_popover_open = false;
        self.workspace.modal_focus_pending = true;
        cx.notify();
    }

    pub(crate) fn copy_image_file_async(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let worker = cx
            .background_executor()
            .spawn(async move { crate::workspace::clipboard_media::copy_image_file_to_clipboard(&path) });
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.message(result.map(|()| "已复制图片到剪贴板".into()), cx);
            });
        })
        .detach();
    }

    fn cleanup_uncommitted_settings_drafts(&mut self) {
        if let Some(Modal::Settings(form)) = &mut self.modal {
            let drafts = std::mem::take(&mut form.draft_wallpapers);
            if !drafts.is_empty() {
                let bg_dir = self.state.paths.backgrounds_dir();
                let saved = self.state.settings.bg_image_path.clone();
                for name in drafts {
                    if name != saved {
                        let _ = std::fs::remove_file(bg_dir.join(name));
                    }
                }
            }
        }
    }

    fn quit_action(&mut self, _: &QuitApp, _: &mut Window, cx: &mut Context<Self>) {
        self.request_quit(cx);
    }

    pub fn active_settings(&self) -> &cm_core::settings::AppSettings {
        match &self.modal {
            Some(Modal::Settings(form)) => &form.settings,
            _ => &self.state.settings,
        }
    }
    pub fn t(&self) -> Theme {
        Theme::from_settings(self.active_settings())
    }
    pub fn active_ui_font(&self) -> &str {
        &self.active_settings().ui_font_family
    }
    pub fn active_sidebar_width(&self) -> f32 {
        self.active_settings().sidebar_width
    }
    pub(crate) fn is_right_inline_preview_active(&self) -> bool {
        self.workspace.right_drawer == Some(crate::workspace::RightDrawerTab::Files)
            && self.workspace.inline_preview.is_some()
    }
    pub(crate) fn effective_right_drawer_width(&self, viewport_w: f32) -> f32 {
        if self.workspace.right_drawer.is_none() {
            return 0.0;
        }
        let left_w = if self.sidebar_hidden {
            0.0
        } else {
            self.active_sidebar_width() + 4.0
        };
        let is_preview = self.is_right_inline_preview_active();
        let raw = if is_preview {
            self.state.settings.right_preview_width
        } else {
            self.state.settings.right_drawer_width
        };
        let (min_w, max_w) = crate::workspace::right_drawer_bounds(viewport_w, left_w, is_preview);
        raw.clamp(min_w, max_w)
    }
    pub fn toggle_dark_light(&mut self, cx: &mut Context<Self>) {
        let mut next = self.state.settings.clone();
        if self.t().is_dark {
            if !cm_core::settings::AppSettings::palette_is_light(&next.palette) {
                self.last_dark_palette = next.palette.clone();
            }
            next.theme = "light".into();
            next.palette = self.last_light_palette.clone();
        } else {
            if cm_core::settings::AppSettings::palette_is_light(&next.palette) {
                self.last_light_palette = next.palette.clone();
            }
            next.theme = "dark".into();
            next.palette = self.last_dark_palette.clone();
        }
        let result = self.state.save_settings(next);
        self.sync_theme(cx);
        self.changed(result, cx);
    }
    pub fn open_explorer(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let result = std::process::Command::new("explorer.exe")
            .arg(&path)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string());
        if let Err(e) = result {
            self.message(Err(e), cx);
        }
    }
    pub fn sync_theme(&mut self, cx: &mut Context<Self>) {
        let active_palette = self.active_settings().palette.clone();
        if cm_core::settings::AppSettings::palette_is_light(&active_palette) {
            self.last_light_palette = active_palette;
        } else {
            self.last_dark_palette = active_palette;
        }
        crate::i18n::set_locale(&self.active_settings().language);
        let t = self.t();
        self.search.update(cx, |input, cx| {
            input.theme = t;
            cx.notify();
        });
        self.palette_search.update(cx, |input, cx| {
            input.theme = t;
            cx.notify();
        });
        if let Some(find_input) = &self.workspace.find_input {
            find_input.update(cx, |input, cx| {
                input.theme = t;
                cx.notify();
            });
        }
        self.update_terminal_themes(t, cx);
        cx.notify();
    }
    pub fn input(
        &mut self,
        value: &str,
        placeholder: &str,
        cx: &mut Context<Self>,
    ) -> Entity<TextInput> {
        let t = self.t();
        let input = cx.new(|cx| TextInput::new(value, placeholder, t, cx));
        self.form_subscriptions
            .push(cx.observe(&input, |_, _, cx| cx.notify()));
        input
    }
    pub fn message(&mut self, result: Result<String, String>, cx: &mut Context<Self>) {
        let (text, error) = match result {
            Ok(text) => (crate::i18n::tr_cow(&text).into_owned(), false),
            Err(error) => (crate::i18n::tr_cow(&error).into_owned(), true),
        };
        self.notice_seq = self.notice_seq.wrapping_add(1);
        let seq = self.notice_seq;
        self.notice = Some((text, error));
        cx.notify();
        let delay = Duration::from_millis(if error { 4500 } else { 2200 });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| {
                if this.notice_seq == seq {
                    this.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub fn changed(&mut self, result: Result<(), String>, cx: &mut Context<Self>) {
        if let Err(error) = result {
            self.message(Err(error), cx);
        }
        self.refresh_health(cx);
        cx.notify();
    }
    pub fn refresh_health(&mut self, cx: &mut Context<Self>) {
        self.workspace.cwd_git_cache.clear();
        let revision = self.state.revision;
        let paths: Vec<_> = self
            .state
            .projects
            .iter()
            .map(|p| (p.id.clone(), self.state.path(p)))
            .collect();
        let show_git = self.state.settings.show_git_branch;
        let worker = cx.background_executor().spawn(async move {
            let paths_only: Vec<_> = paths.iter().map(|(_, path)| path.clone()).collect();
            let exists = cm_core::health::check_paths_exist(&paths_only);
            paths
                .into_iter()
                .zip(exists)
                .map(|((id, path), exists)| {
                    let healthy = exists && Path::new(&path).is_dir();
                    let branch = if healthy && show_git {
                        read_git_branch(Path::new(&path))
                    } else {
                        None
                    };
                    (id, PathInfo { healthy, branch })
                })
                .collect::<HashMap<_, _>>()
        });
        cx.spawn(async move |this, cx| {
            let health = worker.await;
            let _ = this.update(cx, |this, cx| {
                if this.state.revision == revision {
                    this.state.health = health;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub fn close_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cleanup_uncommitted_settings_drafts();
        self.modal = None;
        self.dropdown = None;
        self.menu = None;
        self.workspace.herdr_menu = None;
        self.workspace.herdr_group_menu = None;
        self.form_subscriptions.clear();
        self.sync_theme(cx);
        window.focus(&self.focus);
        self.restore_terminal_focus(cx);
        cx.notify();
    }
    pub(crate) fn open_snippets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_snippets_action(&OpenSnippets, window, cx);
    }
    pub fn open_palette(&mut self, _: &OpenPalette, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.close_modal(window, cx);
        self.palette_index = 0;
        self.palette_search
            .update(cx, |input, cx| input.set("", cx));
        self.modal = Some(Modal::Palette);
        window.focus(&self.palette_search.read(cx).focus);
        cx.notify();
    }
    fn escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.herdr_group_menu.take().is_some() {
            cx.notify();
        } else if self.workspace.find_open {
            self.close_terminal_find(window, cx);
        } else if self.dropdown.take().is_some()
            || self.menu.take().is_some()
            || self.workspace.herdr_menu.take().is_some()
            || self.workspace.pane_menu.take().is_some()
            || self.workspace.tab_menu.take().is_some()
            || self.workspace.subagent_drawer_tab.take().is_some()
            || std::mem::take(&mut self.workspace.agents_popover_open)
            || self.workspace.dismiss_close_confirm()
        {
            cx.notify();
        } else if matches!(&self.modal, Some(Modal::Snippets(state)) if state.editing.is_some()) {
            self.finish_snippet_edit(window, cx);
        } else if self.modal.is_some() {
            self.close_modal(window, cx);
        }
    }

    fn finish_layout_resizes(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        let mut settings_changed = false;
        if self.herdr_resizing {
            self.herdr_resizing = false;
            changed = true;
        }
        if self.resizing {
            self.resizing = false;
            changed = true;
            settings_changed = true;
        }
        if self.right_resizing {
            self.right_resizing = false;
            changed = true;
            settings_changed = true;
        }
        if settings_changed
            && let Err(error) = self
                .state
                .settings
                .save(self.state.paths.settings_path())
                .map_err(|error| error.to_string())
        {
            self.message(Err(error), cx);
        }
        if changed {
            self.notify_visible_terminals(cx);
            cx.notify();
        }
    }
    fn new_project_action(&mut self, _: &NewProject, window: &mut Window, cx: &mut Context<Self>) {
        self.open_project(None, None, false, window, cx);
    }
    fn new_group_action(&mut self, _: &NewGroup, window: &mut Window, cx: &mut Context<Self>) {
        self.open_group(None, None, window, cx);
    }
    fn settings_action(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(window, cx);
    }
    fn confirm(&mut self, _: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.find_open {
            self.step_terminal_find(1, cx);
            return;
        }
        self.confirm_current(false, window, cx);
    }
    fn confirm_external(
        &mut self,
        _: &ConfirmExternal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.find_open {
            self.step_terminal_find(-1, cx);
            return;
        }
        self.confirm_current(true, window, cx);
    }
    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        self.navigate(-1, cx);
    }
    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        self.navigate(1, cx);
    }
    fn next_focus(&mut self, _: &Tab, window: &mut Window, _: &mut Context<Self>) {
        window.focus_next();
    }
    fn previous_focus(&mut self, _: &PreviousTab, window: &mut Window, _: &mut Context<Self>) {
        window.focus_prev();
    }

    pub fn launch(&mut self, id: &str, external: bool, cx: &mut Context<Self>) {
        let Some(project) = self.state.project(id).cloned() else {
            return;
        };
        if !external && let Some(tab) = self.running_project_tab(&project.id, cx) {
            self.focus_terminal_tab(tab, cx);
            return;
        }
        let tab = match crate::state::external_tab_with_projects(
            &project,
            &self.state.groups,
            &self.state.projects,
            &self.state.settings,
        ) {
            Ok(tab) => tab,
            Err(e) => {
                self.message(Err(e), cx);
                return;
            }
        };
        if !external && self.state.settings.default_open_mode == OpenMode::Embedded {
            if project.use_herdr {
                self.launch_in_herdr(&project.id, cx);
                return;
            }
            match build_shell_launch(
                &tab.shell,
                tab.cwd.as_deref(),
                tab.startup_cmd.as_deref(),
                &tab.env_vars,
            ) {
                Ok(mut spec) => {
                    let history_mode = self.shell_history_mode(Some(&project.id));
                    apply_shell_history_isolation(&mut spec, &tab.shell, &history_mode);
                    let request = OpenEmbeddedTerminal {
                        project_id: project.id,
                        title: project.name,
                        cli_tool: project.cli_tool,
                        spec,
                        herdr_address: None,
                        shell_only: false,
                        startup_cmd: None,
                    };
                    self.open_embedded(request, cx);
                }
                Err(e) => self.message(Err(e), cx),
            }
            return;
        }
        let program = self.state.settings.external_terminal.clone();
        let id = id.to_owned();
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
                if result.is_ok() {
                    this.workspace.external_ids.insert(id);
                    this.sync_running(cx);
                }
                this.message(
                    result.map(|()| {
                        "已发送到外部终端。运行中列表记录本次打开的项目；可右键移除。".into()
                    }),
                    cx,
                );
            });
        })
        .detach();
    }

    pub fn database_job(
        &mut self,
        operation: impl FnOnce(&mut Database) -> Result<String, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        let database = self.state.database.clone();
        let worker = cx.background_executor().spawn(async move {
            let mut guard = database.lock().map_err(|e| e.to_string())?;
            operation(&mut guard)
        });
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                let result = result.and_then(|message| this.state.reload().map(|()| message));
                this.message(result, cx);
                this.refresh_health(cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub fn choose_directory(
        &mut self,
        input: Entity<TextInput>,
        name: Option<Entity<TextInput>>,
        cx: &mut Context<Self>,
    ) {
        let response = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(crate::i18n::tr("选择项目目录").into()),
        });
        cx.spawn(async move |this, cx| match response.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.first() {
                    let _ = this.update(cx, |_, cx| {
                        input.update(cx, |input, cx| input.set(&path.to_string_lossy(), cx));
                        if let Some(name) = name {
                            if name.read(cx).value().trim().is_empty() {
                                let value = path.file_name().unwrap_or_default().to_string_lossy();
                                name.update(cx, |input, cx| input.set(&value, cx));
                            }
                        }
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
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::ui::icons::set_ui_scale_factor(window.scale_factor());
        if let Some(milliseconds) = self.smoke_test_ms.take() {
            self.refresh_health(cx);
            let completed = self.smoke_completed.clone();
            window.on_next_frame(move |_, cx| {
                eprintln!("M3_SMOKE first_frame_rendered wait_ms={milliseconds}");
                let timer = cx
                    .background_executor()
                    .timer(Duration::from_millis(u64::from(milliseconds)));
                cx.spawn(async move |cx| {
                    timer.await;
                    let _ = cx.update(|cx| {
                        completed.set(true);
                        eprintln!("M3_SMOKE completed");
                        cx.quit();
                    });
                })
                .detach();
            });
        } else if self.state.health.is_empty()
            && !self.state.projects.is_empty()
            && self.state.revision == 1
        {
            self.state.revision += 1;
            self.refresh_health(cx);
        }
        let t = self.t();
        let titlebar = self.render_titlebar(window, cx);
        let sidebar = self.render_sidebar(window, cx);
        let workspace = self.render_workspace(window, cx);
        let modal = self.render_modal(window, cx);
        let menu = self.render_context_menu(cx);
        let herdr_menu = self.render_herdr_context_menu(cx);
        let herdr_group_menu = self.render_herdr_group_menu(cx);
        let dropdown = self.render_dropdown(window, cx);
        div()
            .id("app")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.stage)
            .text_color(t.text)
            .font(ui_font(self.active_ui_font()))
            .text_size(px(13.))
            .on_action(cx.listener(Self::open_palette))
            .on_action(cx.listener(Self::open_snippets_action))
            .on_action(cx.listener(Self::new_project_action))
            .on_action(cx.listener(Self::new_group_action))
            .on_action(cx.listener(Self::settings_action))
            .on_action(cx.listener(Self::quit_action))
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::confirm_external))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::next_focus))
            .on_action(cx.listener(Self::previous_focus))
            .on_action(cx.listener(Self::workspace_new_action))
            .on_action(cx.listener(Self::workspace_close_action))
            .on_action(cx.listener(Self::workspace_next_action))
            .on_action(cx.listener(Self::workspace_previous_action))
            .on_action(cx.listener(Self::workspace_right_action))
            .on_action(cx.listener(Self::workspace_down_action))
            .on_action(cx.listener(Self::workspace_sidebar_action))
            .on_action(cx.listener(Self::workspace_find_action))
            .on_action(cx.listener(Self::workspace_select_tab_action))
            .on_action(cx.listener(Self::workspace_zoom_in))
            .on_action(cx.listener(Self::workspace_zoom_out))
            .on_action(cx.listener(Self::workspace_zoom_reset))
            .on_action(cx.listener(Self::workspace_broadcast_action))
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, window, cx| {
                this.drag_workspace_split(event.position, cx);
                if this.resizing {
                    let width = f32::from(event.position.x) - this.resize_start;
                    this.state.settings.sidebar_width = width.clamp(220., 420.);
                    cx.notify();
                }
                if this.herdr_resizing {
                    let (min_h, max_h) = crate::sidebar::herdr_panel_bounds(f32::from(
                        window.viewport_size().height,
                    ));
                    let delta = this.herdr_resize_start_y - f32::from(event.position.y);
                    this.herdr_panel_height =
                        (this.herdr_resize_start_h + delta).clamp(min_h, max_h);
                    cx.notify();
                }
                if this.right_resizing {
                    let vp_w = f32::from(window.viewport_size().width);
                    let left_w = if this.sidebar_hidden {
                        0.0
                    } else {
                        this.active_sidebar_width() + 4.0
                    };
                    let is_preview = this.is_right_inline_preview_active();
                    let (min_w, max_w) =
                        crate::workspace::right_drawer_bounds(vp_w, left_w, is_preview);
                    let delta = this.right_resize_start_x - f32::from(event.position.x);
                    let next_w = (this.right_resize_start_w + delta).clamp(min_w, max_w);
                    if is_preview {
                        this.state.settings.right_preview_width = next_w;
                    } else {
                        this.state.settings.right_drawer_width = next_w;
                    }
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.finish_workspace_drag(cx);
                    this.finish_layout_resizes(cx);
                }),
            )
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.finish_workspace_drag(cx);
                    this.finish_layout_resizes(cx);
                }),
            )
            .child(titlebar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .track_focus(&self.focus)
                    .child(sidebar)
                    .child(workspace)
                    .when_some(modal, |s, modal| s.child(modal))
                    .when_some(menu, |s, menu| s.child(menu))
                    .when_some(herdr_menu, |s, menu| s.child(menu))
                    .when_some(herdr_group_menu, |s, menu| s.child(menu))
                    .when_some(dropdown, |s, dropdown| s.child(dropdown))
                    .when_some(self.notice.clone(), |s, (message, error)| {
                        let badge_color = if error { t.danger } else { t.green };
                        s.child(
                            div()
                                .id("floating-toast")
                                .absolute()
                                .bottom(px(34.))
                                .right(px(14.))
                                .max_w(px(400.))
                                .px(px(12.))
                                .py(px(7.))
                                .rounded_full()
                                .bg(t.surface)
                                .border_1()
                                .border_color(badge_color.opacity(0.5))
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
                                        .text_color(if error { t.danger } else { t.text })
                                        .child(message),
                                ),
                        )
                    })
                    .when(self.busy, |s| {
                        s.child(
                            div()
                                .absolute()
                                .inset_0()
                                .bg(rgba(0x161514aa))
                                .flex()
                                .items_center()
                                .justify_center()
                                .occlude()
                                .child(
                                    div()
                                        .p(px(24.))
                                        .rounded_md()
                                        .bg(t.surface)
                                        .child(crate::i18n::tr("正在处理数据，请稍候…")),
                                ),
                        )
                    }),
            )
    }
}
