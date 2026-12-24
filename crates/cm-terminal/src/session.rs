//! A GUI-independent ANSI terminal session backed by `cm-pty`.

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{
    Color, Handler, KeyboardModes, KeyboardModesApplyBehavior, NamedColor, NamedPrivateMode,
    PrivateMode, Rgb,
};
pub use alacritty_terminal::vte::ansi::CursorShape;
use cm_pty::conpty::PtyProcess;
use cm_pty::shell::PtySpawnSpec;
use std::io::Read;
#[cfg(windows)]
use std::io::Write;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    Running,
    Exited(Option<i32>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorSnapshot {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellSnapshot {
    pub character: char,
    pub combining: Vec<char>,
    pub wide: bool,
    pub foreground: Option<ColorSnapshot>,
    pub background: Option<ColorSnapshot>,
    pub fg_ansi: Option<u8>,
    pub bg_ansi: Option<u8>,
    pub wide_char_spacer: bool,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionActivity {
    pub last_output_at: Option<Instant>,
    pub output_bytes: u64,
    pub bell_count: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorSnapshot {
    pub column: usize,
    pub line: i32,
    pub shape: CursorShape,
    pub visible: bool,
}

/// Lightweight per-row metadata queried on demand for cross-line click-to-move-cursor.
/// Keeping this out of `CellSnapshot` avoids any per-frame rendering or memory overhead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorLineInfo {
    pub line: i32,
    pub columns: usize,
    pub cells: Vec<(char, usize, usize)>,
    pub wrapped_to_next: bool,
    pub dominant_bg: Option<ColorSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderSnapshot {
    pub columns: usize,
    pub rows: usize,
    pub cells: Vec<Vec<CellSnapshot>>,
    pub cursor: CursorSnapshot,
    pub title: Option<String>,
    pub alternate_screen: bool,
    pub display_offset: usize,
    pub scrollback_lines: usize,
    pub selection: Option<String>,
    pub selection_range: Option<SelectionRangeSnapshot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionRangeSnapshot {
    pub start_line: i32,
    pub start_column: usize,
    pub end_line: i32,
    pub end_column: usize,
    pub block: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerminalModes {
    pub app_cursor: bool,
    pub bracketed_paste: bool,
    pub mouse_reporting: bool,
    pub sgr_mouse: bool,
    pub mouse_motion: bool,
    pub mouse_drag: bool,
    pub alternate_screen: bool,
    pub kitty_keyboard: bool,
    pub kitty_report_all_keys: bool,
}

#[derive(Default)]
struct SessionEvents {
    title: Option<String>,
    wakeups: usize,
    replies: Vec<String>,
    size: Option<WindowSize>,
    fg_color: Option<ColorSnapshot>,
    bg_color: Option<ColorSnapshot>,
    last_output_at: Option<Instant>,
    output_bytes: u64,
    bell_count: u64,
}

impl SessionEvents {
    fn take_replies(
        &mut self,
        elapsed: Duration,
        suppress_initial_replies: Duration,
    ) -> Vec<String> {
        if elapsed < suppress_initial_replies {
            self.replies.clear();
            Vec::new()
        } else {
            std::mem::take(&mut self.replies)
        }
    }
}

#[derive(Clone)]
struct EventProxy {
    events: Arc<Mutex<SessionEvents>>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl EventListener for EventProxy {
    fn send_event(&self, event: Event) {
        let should_wake = matches!(
            &event,
            Event::Wakeup | Event::Title(_) | Event::ResetTitle | Event::Bell
        );
        if let Ok(mut events) = self.events.lock() {
            match event {
                Event::Title(title) => events.title = Some(title),
                Event::ResetTitle => events.title = None,
                Event::Wakeup => events.wakeups = events.wakeups.saturating_add(1),
                Event::Bell => events.bell_count = events.bell_count.saturating_add(1),
                Event::PtyWrite(text) => events.replies.push(text),
                Event::TextAreaSizeRequest(format) => {
                    if let Some(size) = events.size {
                        events.replies.push(format(size));
                    }
                }
                Event::ColorRequest(index, format) => {
                    let color = if index <= 255 {
                        indexed_color(index as u8)
                    } else if index == 256 {
                        events.fg_color.unwrap_or(ColorSnapshot {
                            r: 230,
                            g: 236,
                            b: 241,
                        })
                    } else {
                        events.bg_color.unwrap_or(ColorSnapshot {
                            r: 14,
                            g: 17,
                            b: 20,
                        })
                    };
                    events.replies.push(format(Rgb {
                        r: color.r,
                        g: color.g,
                        b: color.b,
                    }));
                }
                _ => {}
            }
        }
        if self.wake.is_some() && should_wake {
            if let Some(wake) = &self.wake {
                wake();
            }
        }
    }
}

pub struct TerminalSession {
    terminal: Arc<Mutex<Term<EventProxy>>>,
    process: Arc<Mutex<Option<PtyProcess>>>,
    state: Arc<Mutex<SessionState>>,
    events: Arc<Mutex<SessionEvents>>,
    proxy: EventProxy,
    resize_seq: Arc<AtomicU64>,
    content_generation: Arc<AtomicU64>,
    reader_thread: Option<JoinHandle<()>>,
    monitor_thread: Option<JoinHandle<()>>,
    #[cfg(windows)]
    process_id: u32,
    #[cfg(windows)]
    writer: Arc<Mutex<std::fs::File>>,
}

#[derive(Clone)]
pub struct TerminalResizeHandle {
    terminal: Arc<Mutex<Term<EventProxy>>>,
    process: Arc<Mutex<Option<PtyProcess>>>,
    events: Arc<Mutex<SessionEvents>>,
    proxy: EventProxy,
    resize_seq: Arc<AtomicU64>,
    content_generation: Arc<AtomicU64>,
}

impl TerminalResizeHandle {
    pub fn next_seq(&self) -> u64 {
        self.resize_seq.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn is_latest(&self, seq: u64) -> bool {
        self.resize_seq.load(Ordering::Acquire) == seq
    }

    fn resize_to_if_latest(&self, seq: u64, cols: u16, rows: u16) -> Result<bool, String> {
        if !self.is_latest(seq) {
            return Ok(false);
        }
        if let Ok(mut events) = self.events.lock() {
            if let Some(size) = events.size.as_mut() {
                size.num_cols = cols;
                size.num_lines = rows;
            }
        }
        self.terminal
            .lock()
            .map_err(|_| "terminal lock poisoned".to_string())?
            .resize(alacritty_terminal::term::test::TermSize::new(
                cols as usize,
                rows as usize,
            ));
        self.content_generation.fetch_add(1, Ordering::Release);
        if !self.is_latest(seq) {
            return Ok(false);
        }
        let process = self
            .process
            .lock()
            .map_err(|_| "PTY process lock poisoned".to_string())?;
        if !self.is_latest(seq) {
            return Ok(false);
        }
        process
            .as_ref()
            .ok_or_else(|| "PTY process closed".to_string())?
            .resize(cols, rows)?;
        Ok(true)
    }

    pub fn apply_if_latest(&self, seq: u64, cols: u16, rows: u16) -> Result<bool, String> {
        if !self.resize_to_if_latest(seq, cols, rows)? {
            return Ok(false);
        }
        self.proxy.send_event(Event::Wakeup);
        Ok(true)
    }

    pub fn nudge_if_latest(&self, seq: u64, cols: u16, rows: u16) -> Result<bool, String> {
        if cols <= 24 || !self.is_latest(seq) {
            return Ok(false);
        }
        if !self.resize_to_if_latest(seq, cols - 1, rows)? {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(45));
        if !self.resize_to_if_latest(seq, cols, rows)? {
            return Ok(false);
        }
        self.proxy.send_event(Event::Wakeup);
        Ok(true)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimelineJumpResult {
    pub target_line: i32,
    pub display_offset: usize,
    pub alternate_screen: bool,
}

impl TerminalSession {
    pub fn spawn(spec: PtySpawnSpec, cols: u16, rows: u16) -> Result<Self, String> {
        Self::spawn_with_options(spec, cols, rows, 4_000, None, Duration::ZERO)
    }

    pub fn spawn_with_scrollback(
        spec: PtySpawnSpec,
        cols: u16,
        rows: u16,
        scrollback: usize,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self, String> {
        Self::spawn_with_options(spec, cols, rows, scrollback, wake, Duration::ZERO)
    }

    pub fn spawn_with_options(
        spec: PtySpawnSpec,
        cols: u16,
        rows: u16,
        scrollback: usize,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
        suppress_initial_replies: Duration,
    ) -> Result<Self, String> {
        let mut process = PtyProcess::spawn(&spec, cols, rows)?;
        #[cfg(windows)]
        let process_id = process.process_id();
        #[cfg(windows)]
        let waiter = process.exit_waiter()?;
        #[cfg(windows)]
        let writer = Arc::new(Mutex::new(process.clone_writer().map_err(|e|e.to_string())?));
        let reader = process
            .take_reader()
            .ok_or_else(|| "PTY reader unavailable".to_string())?;
        let events = Arc::new(Mutex::new(SessionEvents {
            size: Some(WindowSize { num_cols: cols, num_lines: rows, cell_width: 8, cell_height: 18 }),
            ..SessionEvents::default()
        }));
        let state = Arc::new(Mutex::new(SessionState::Running));
        let proxy = EventProxy {
            events: Arc::clone(&events),
            wake,
        };
        let terminal = Arc::new(Mutex::new(Term::new(
            Config {
                scrolling_history: scrollback,
                kitty_keyboard: true,
                ..Config::default()
            },
            &alacritty_terminal::term::test::TermSize::new(cols as usize, rows as usize),
            proxy.clone(),
        )));
        let process = Arc::new(Mutex::new(Some(process)));
        let terminal_for_thread = Arc::clone(&terminal);
        let proxy_for_thread = proxy.clone();
        let content_generation = Arc::new(AtomicU64::new(1));
        let content_generation_for_reader = Arc::clone(&content_generation);
        #[cfg(not(windows))]
        let process_for_reader = Arc::clone(&process);
        #[cfg(windows)]
        let writer_for_reader = writer.clone();
        let reader_thread = std::thread::Builder::new()
            .name("cm-terminal-reader".into())
            .spawn(move || {
                let mut reader = reader;
                let started_at = Instant::now();
                let mut parser: alacritty_terminal::vte::ansi::Processor<
                    alacritty_terminal::vte::ansi::StdSyncHandler,
                > = alacritty_terminal::vte::ansi::Processor::new();
                let mut buffer = [0u8; 16 * 1024];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(count) => {
                            if let Ok(mut events) = proxy_for_thread.events.lock() {
                                events.last_output_at = Some(Instant::now());
                                events.output_bytes =
                                    events.output_bytes.saturating_add(count as u64);
                            }
                            if let Ok(mut terminal) = terminal_for_thread.lock() {
                                parser.advance(&mut *terminal, &buffer[..count]);
                                content_generation_for_reader.fetch_add(1, Ordering::Release);
                            }
                            let replies = proxy_for_thread
                                .events
                                .lock()
                                .map(|mut events| {
                                    events.take_replies(
                                        started_at.elapsed(),
                                        suppress_initial_replies,
                                    )
                                })
                                .unwrap_or_default();
                            if !replies.is_empty() {
                                #[cfg(windows)]
                                if let Ok(mut writer) = writer_for_reader.lock() {
                                    for reply in replies {
                                        let _ = writer.write_all(reply.as_bytes());
                                    }
                                    let _ = writer.flush();
                                }
                                #[cfg(not(windows))]
                                if let Ok(mut process) = process_for_reader.lock() {
                                    if let Some(process) = process.as_mut() {
                                        for reply in replies {
                                            let _ = process.write_input(reply.as_bytes());
                                        }
                                    }
                                }
                            }
                            if parser.sync_bytes_count() == 0 {
                                proxy_for_thread.send_event(Event::Wakeup);
                            }
                        }
                        Err(_) => break,
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        let process_for_monitor = Arc::clone(&process);
        let state_for_monitor = Arc::clone(&state);
        let proxy_for_monitor = proxy.clone();
        let monitor_thread = std::thread::Builder::new()
            .name("cm-terminal-process".into())
            .spawn(move || {
                #[cfg(windows)] {
                    let code = waiter.wait().ok();
                    if let Ok(mut state) = state_for_monitor.lock() {
                        *state = SessionState::Exited(code);
                    }
                    if let Ok(mut process) = process_for_monitor.lock() { process.take(); }
                    proxy_for_monitor.send_event(Event::Wakeup);
                }
                #[cfg(not(windows))]
                loop {
                    let status = match process_for_monitor.lock() {
                        Ok(mut process) => match process.as_mut() {
                            Some(process) => process.try_exit_status().unwrap_or(Some(-1)),
                            None => None,
                        },
                        Err(_) => Some(-1),
                    };
                    if let Some(code) = status {
                        if let Ok(mut process) = process_for_monitor.lock() {
                            process.take();
                        }
                        if let Ok(mut state) = state_for_monitor.lock() {
                            *state = SessionState::Exited(Some(code));
                        }
                        proxy_for_monitor.send_event(Event::Wakeup);
                        break;
                    }
                    let process_open = process_for_monitor
                        .lock()
                        .map(|process| process.is_some())
                        .unwrap_or(false);
                    if !process_open {
                        if let Ok(mut state) = state_for_monitor.lock() {
                            *state = SessionState::Exited(None);
                        }
                        proxy_for_monitor.send_event(Event::Wakeup);
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Self {
            terminal,
            process,
            state,
            events,
            proxy,
            resize_seq: Arc::new(AtomicU64::new(0)),
            content_generation,
            reader_thread: Some(reader_thread),
            monitor_thread: Some(monitor_thread),
            #[cfg(windows)]
            process_id,
            #[cfg(windows)]
            writer,
        })
    }

    pub fn write_bytes(&self, bytes: &[u8]) -> Result<(), String> {
        #[cfg(windows)] {
            if !matches!(self.state(), SessionState::Running) { return Err("PTY process closed".into()); }
            return self.writer.lock().map_err(|e|e.to_string())?
                .write_all(bytes).map_err(|e|e.to_string());
        }
        #[cfg(not(windows))]
        self.process
            .lock()
            .map_err(|_| "PTY process lock poisoned".to_string())?
            .as_mut()
            .ok_or_else(|| "PTY process closed".to_string())?
            .write_input(bytes)
            .map_err(|error| error.to_string())
    }

    pub fn write_str(&self, text: &str) -> Result<(), String> {
        self.write_bytes(text.as_bytes())
    }

    pub fn paste_text(&self, text: &str) -> Result<(), String> {
        self.write_str(&self.prepare_paste_text(text)?)
    }

    /// Build the exact paste payload, including the active bracketed-paste wrapper
    /// and Windows ConPTY Win32 Input Mode encoding for OEM-mangled Unicode symbols.
    pub fn prepare_paste_text(&self, text: &str) -> Result<String, String> {
        // A pasted ESC must not be able to terminate the bracketed-paste wrapper.
        let text = text.replace('\x1b', "").replace("\r\n", "\n");
        let payload = {
            let mut terminal = self
                .terminal
                .lock()
                .map_err(|_| "terminal lock poisoned".to_string())?;
            prepare_paste(&mut terminal, &text)
        };
        Ok(payload)
    }

    /// Build the wire payload for committed text input (including IME commits),
    /// encoding Windows ConPTY OEM-mangled Unicode symbols (e.g. `“”`, `‘’`, `—`, `…`, `°`)
    /// via Win32 Input Mode so TUI agents and Windows shells never silently drop them.
    pub fn prepare_text_input(&self, text: &str) -> Result<String, String> {
        let mut terminal = self
            .terminal
            .lock()
            .map_err(|_| "terminal lock poisoned".to_string())?;
        Ok(prepare_text_input(&mut terminal, text))
    }

    pub fn is_at_windows_shell_prompt(&self) -> bool {
        let Ok(terminal) = self.terminal.lock() else {
            return false;
        };
        !terminal.mode().contains(TermMode::ALT_SCREEN)
            && looks_like_windows_shell_prompt(&cursor_line(&terminal))
    }

    pub fn disarm_stale_input_modes(&self) -> Result<(), String> {
        let mut terminal = self
            .terminal
            .lock()
            .map_err(|_| "terminal lock poisoned".to_string())?;
        let should_disarm = !terminal.mode().contains(TermMode::ALT_SCREEN)
            && looks_like_windows_shell_prompt(&cursor_line(&terminal));
        if should_disarm {
            disarm_stale_input_modes(&mut terminal);
        }
        drop(terminal);
        if should_disarm {
            self.proxy.send_event(Event::Wakeup);
        }
        Ok(())
    }

    pub fn reset_terminal_state(&self) -> Result<(), String> {
        let mut terminal = self
            .terminal
            .lock()
            .map_err(|_| "terminal lock poisoned".to_string())?;
        <Term<EventProxy> as Handler>::reset_state(&mut *terminal);
        self.events
            .lock()
            .map_err(|_| "terminal event lock poisoned".to_string())?
            .replies
            .clear();
        drop(terminal);
        self.content_generation.fetch_add(1, Ordering::Release);
        self.proxy.send_event(Event::Wakeup);
        Ok(())
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        let handle = self.resize_handle();
        let seq = handle.next_seq();
        handle.apply_if_latest(seq, cols, rows).map(|_| ())
    }

    pub fn resize_handle(&self) -> TerminalResizeHandle {
        TerminalResizeHandle {
            terminal: Arc::clone(&self.terminal),
            process: Arc::clone(&self.process),
            events: Arc::clone(&self.events),
            proxy: self.proxy.clone(),
            resize_seq: Arc::clone(&self.resize_seq),
            content_generation: Arc::clone(&self.content_generation),
        }
    }

    pub fn generation(&self) -> u64 {
        self.content_generation.load(Ordering::Acquire)
    }

    pub fn set_cell_size(&self, width: u16, height: u16) {
        if let Ok(mut events) = self.events.lock() {
            if let Some(size) = events.size.as_mut() {
                size.cell_width = width;
                size.cell_height = height;
            }
        }
    }

    pub fn set_theme_colors(&self, fg: ColorSnapshot, bg: ColorSnapshot) {
        if let Ok(mut events) = self.events.lock() {
            events.fg_color = Some(fg);
            events.bg_color = Some(bg);
        }
    }

    pub fn activity(&self) -> SessionActivity {
        self.events
            .lock()
            .map(|events| SessionActivity {
                last_output_at: events.last_output_at,
                output_bytes: events.output_bytes,
                bell_count: events.bell_count,
            })
            .unwrap_or_default()
    }

    /// Lightweight screen text extraction for zero-config AI agent & subagent detection.
    pub fn visible_lines(&self) -> Vec<String> {
        let Ok(terminal) = self.terminal.lock() else {
            return Vec::new();
        };
        let grid = terminal.grid();
        let columns = grid.columns();
        let rows = grid.screen_lines();
        let mut lines = Vec::with_capacity(rows);
        for row in 0..rows {
            let line = Line(row as i32);
            let mut text = String::with_capacity(columns);
            for col in 0..columns {
                let cell = &grid[line][Column(col)];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                text.push(cell.c);
            }
            let trimmed = text.trim_end();
            if !trimmed.is_empty() {
                lines.push(trimmed.to_string());
            }
        }
        lines
    }

    #[cfg(windows)]
    pub fn process_id(&self) -> u32 { self.process_id }

    pub fn select_word(&self, line: i32, column: usize) -> Result<(), String> {
        let mut terminal = self.terminal.lock().map_err(|e| e.to_string())?;
        terminal.selection = Some(Selection::new(SelectionType::Semantic,
            Point::new(Line(line), Column(column)), Side::Left));
        self.content_generation.fetch_add(1, Ordering::Release);
        Ok(())
    }

    pub fn select_line(&self, line: i32) -> Result<(), String> {
        let mut terminal = self.terminal.lock().map_err(|e| e.to_string())?;
        terminal.selection = Some(Selection::new(
            SelectionType::Lines,
            Point::new(Line(line), Column(0)),
            Side::Left,
        ));
        self.content_generation.fetch_add(1, Ordering::Release);
        Ok(())
    }

    pub fn select_cells(&self, start: (i32, usize), end: (i32, usize)) -> Result<(), String> {
        self.set_selection(Point::new(Line(start.0), Column(start.1)),
            Point::new(Line(end.0), Column(end.1)))
    }

    pub fn select_all(&self) -> Result<(), String> {
        let mut terminal = self.terminal.lock().map_err(|e| e.to_string())?;
        let history = terminal.grid().history_size() as i32;
        let rows = terminal.grid().screen_lines().saturating_sub(1) as i32;
        let last_col = terminal.grid().columns().saturating_sub(1);
        let mut selection = Selection::new(
            SelectionType::Simple,
            Point::new(Line(-history), Column(0)),
            Side::Left,
        );
        selection.update(Point::new(Line(rows), Column(last_col)), Side::Right);
        terminal.selection = Some(selection);
        self.content_generation.fetch_add(1, Ordering::Release);
        Ok(())
    }

    pub fn clear_screen(&self) -> Result<(), String> { self.write_bytes(b"\x0c") }

    pub fn scroll_display(&self, delta_lines: i32) -> Result<(), String> {
        self.terminal
            .lock()
            .map_err(|_| "terminal lock poisoned".to_string())?
            .scroll_display(Scroll::Delta(delta_lines));
        self.content_generation.fetch_add(1, Ordering::Release);
        Ok(())
    }

    pub fn scroll_to_top(&self) -> Result<(), String> {
        let mut terminal = self
            .terminal
            .lock()
            .map_err(|_| "terminal lock poisoned".to_string())?;
        scroll_terminal_to_top(&mut terminal);
        self.content_generation.fetch_add(1, Ordering::Release);
        Ok(())
    }

    pub fn dump_all_text(&self) -> Result<String, String> {
        let terminal = self
            .terminal
            .lock()
            .map_err(|_| "terminal lock poisoned".to_string())?;
        Ok(dump_terminal_text(&terminal))
    }

    pub fn scroll_to_bottom(&self) -> Result<(), String> {
        self.terminal
            .lock()
            .map_err(|_| "terminal lock poisoned".to_string())?
            .scroll_display(Scroll::Bottom);
        self.content_generation.fetch_add(1, Ordering::Release);
        Ok(())
    }

    pub fn scroll_to_line(&self, target_line: i32) -> Result<(), String> {
        let mut terminal = self
            .terminal
            .lock()
            .map_err(|_| "terminal lock poisoned".to_string())?;
        let rows = terminal.grid().screen_lines() as i32;
        let history = terminal.grid().history_size() as i32;
        let desired_top = (target_line - rows / 3).clamp(-history, 0);
        let desired_offset = (-desired_top).clamp(0, history) as usize;
        let current_offset = terminal.grid().display_offset() as i32;
        let delta = desired_offset as i32 - current_offset;
        if delta != 0 {
            terminal.scroll_display(Scroll::Delta(delta));
            self.content_generation.fetch_add(1, Ordering::Release);
        }
        Ok(())
    }

    /// Returns the monotonic absolute scrollback-aware row coordinate of the cursor
    /// (`history_size + cursor.line`) along with the trimmed text currently on the cursor's line.
    pub fn cursor_anchor(&self) -> (i64, String) {
        let Ok(terminal) = self.terminal.lock() else {
            return (0, String::new());
        };
        let grid = terminal.grid();
        let line = grid.cursor.point.line;
        let abs_line = grid.history_size() as i64 + line.0 as i64;
        let cols = grid.columns();
        let mut text = String::with_capacity(cols);
        for col in 0..cols {
            let cell = &grid[line][Column(col)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            text.push(cell.c);
        }
        (abs_line, text.trim().to_string())
    }

    /// Returns the current monotonic absolute row coordinate (`history_size + cursor.line`).
    pub fn current_abs_line(&self) -> i64 {
        let Ok(terminal) = self.terminal.lock() else {
            return 0;
        };
        let grid = terminal.grid();
        grid.history_size() as i64 + grid.cursor.point.line.0 as i64
    }

    /// Scroll to a recorded timeline anchor (`abs_line = history_size + cursor.line` at event time),
    /// optionally refining the exact row via nearest text match in scrollback.
    pub fn scroll_to_abs_line(
        &self,
        abs_line: i64,
        needle: Option<&str>,
    ) -> Result<TimelineJumpResult, String> {
        let snippet: Option<String> = needle.and_then(|raw| {
            let first_line = raw.lines().map(str::trim).find(|l| !l.is_empty())?;
            let chars: Vec<char> = first_line.chars().take(36).collect();
            (chars.len() >= 4).then(|| chars.into_iter().collect())
        });
        let matches = snippet
            .as_deref()
            .map(|q| self.search_matches(q))
            .unwrap_or_default();

        let mut terminal = self
            .terminal
            .lock()
            .map_err(|_| "terminal lock poisoned".to_string())?;
        if terminal.mode().contains(TermMode::ALT_SCREEN) {
            return Ok(TimelineJumpResult {
                target_line: 0,
                display_offset: 0,
                alternate_screen: true,
            });
        }
        let rows = terminal.grid().screen_lines() as i32;
        let history = terminal.grid().history_size() as i64;
        let estimated = (abs_line - history).clamp(-history, (rows - 1).max(0) as i64) as i32;
        let target_line = matches
            .iter()
            .map(|&(line, _, _)| line)
            .min_by_key(|&line| ((line as i64 + history) - abs_line).abs())
            .unwrap_or(estimated);

        let history_i32 = history.min(i32::MAX as i64) as i32;
        let desired_top = (target_line - rows / 4).clamp(-history_i32, 0);
        let desired_offset = (-desired_top).clamp(0, history_i32) as usize;
        let current_offset = terminal.grid().display_offset() as i32;
        let delta = desired_offset as i32 - current_offset;
        if delta != 0 {
            terminal.scroll_display(Scroll::Delta(delta));
            self.content_generation.fetch_add(1, Ordering::Release);
        }
        Ok(TimelineJumpResult {
            target_line,
            display_offset: terminal.grid().display_offset(),
            alternate_screen: false,
        })
    }

    /// Returns lightweight per-row metadata around `center_line` on the visible screen
    /// for cross-line click-to-move-cursor boundary detection and step counting.
    pub fn cursor_region_lines(&self, center_line: i32, radius: usize) -> Vec<CursorLineInfo> {
        let Ok(terminal) = self.terminal.lock() else {
            return Vec::new();
        };
        extract_cursor_region_lines(&terminal, center_line, radius)
    }

    /// Returns the plain text of a specific visible/scrollback line for URL/path click detection.
    pub fn line_text_with_cols(&self, line_idx: i32) -> Vec<(char, usize, usize)> {
        let Ok(terminal) = self.terminal.lock() else {
            return Vec::new();
        };
        let grid = terminal.grid();
        let rows = grid.screen_lines() as i32;
        let history = grid.history_size() as i32;
        if line_idx < -history || line_idx >= rows {
            return Vec::new();
        }
        let line = Line(line_idx);
        let cols = grid.columns();
        let mut out = Vec::with_capacity(cols);
        for col in 0..cols {
            let cell = &grid[line][Column(col)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let span = if cell.flags.contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };
            out.push((cell.c, col, span));
        }
        out
    }

    /// Case-insensitive search across scrollback and visible grid.
    /// Returns `(line, start_col, col_span)` tuples, capped at 500 matches.
    pub fn search_matches(&self, query: &str) -> Vec<(i32, usize, usize)> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        let Ok(terminal) = self.terminal.lock() else {
            return Vec::new();
        };
        let grid = terminal.grid();
        let columns = grid.columns();
        let rows = grid.screen_lines() as i32;
        let history = grid.history_size() as i32;
        let needle_chars: Vec<char> = needle.chars().collect();
        let mut matches = Vec::new();
        for line_idx in -history..rows {
            let line = Line(line_idx);
            let mut row_chars: Vec<(char, usize, usize)> = Vec::with_capacity(columns);
            for col in 0..columns {
                let cell = &grid[line][Column(col)];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                let span = if cell.flags.contains(Flags::WIDE_CHAR) {
                    2
                } else {
                    1
                };
                for lc in cell.c.to_lowercase() {
                    row_chars.push((lc, col, span));
                }
            }
            if row_chars.len() < needle_chars.len() {
                continue;
            }
            let mut i = 0;
            while i + needle_chars.len() <= row_chars.len() {
                if (0..needle_chars.len()).all(|k| row_chars[i + k].0 == needle_chars[k]) {
                    let start_col = row_chars[i].1;
                    let last = row_chars[i + needle_chars.len() - 1];
                    let end_col = last.1 + last.2;
                    matches.push((line_idx, start_col, end_col.saturating_sub(start_col).max(1)));
                    if matches.len() >= 500 {
                        return matches;
                    }
                    i += needle_chars.len();
                } else {
                    i += 1;
                }
            }
        }
        matches
    }

    pub fn set_selection(&self, start: Point, end: Point) -> Result<(), String> {
        let mut terminal = self
            .terminal
            .lock()
            .map_err(|_| "terminal lock poisoned".to_string())?;
        terminal.selection = Some(Selection::new(SelectionType::Simple, start, Side::Left));
        if let Some(selection) = terminal.selection.as_mut() {
            selection.update(end, Side::Right);
        }
        self.content_generation.fetch_add(1, Ordering::Release);
        Ok(())
    }

    pub fn clear_selection(&self) -> Result<(), String> {
        self.terminal
            .lock()
            .map_err(|_| "terminal lock poisoned".to_string())?
            .selection = None;
        self.content_generation.fetch_add(1, Ordering::Release);
        Ok(())
    }

    pub fn selected_text(&self) -> Option<String> {
        self.terminal.lock().ok()?.selection_to_string()
    }

    pub fn state(&self) -> SessionState {
        self.state
            .lock()
            .map(|state| *state)
            .unwrap_or(SessionState::Exited(None))
    }

    pub fn modes(&self) -> TerminalModes {
        let Ok(terminal) = self.terminal.lock() else {
            return TerminalModes::default();
        };
        terminal_modes(*terminal.mode())
    }

    pub fn title(&self) -> Option<String> {
        self.events.lock().ok()?.title.clone()
    }

    pub fn snapshot(&self) -> Result<RenderSnapshot, String> {
        let terminal = self
            .terminal
            .lock()
            .map_err(|_| "terminal lock poisoned".to_string())?;
        let title = self
            .events
            .lock()
            .map_err(|_| "terminal event lock poisoned".to_string())?
            .title
            .clone();
        Ok(render_snapshot(&terminal, title))
    }

    pub fn wait_for_exit(&self, timeout: Duration) -> SessionState {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if !matches!(self.state(), SessionState::Running) {
                return self.state();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.state()
    }

    pub fn kill(&self) -> Result<(), String> {
        if let Some(process) = self
            .process
            .lock()
            .map_err(|_| "PTY process lock poisoned".to_string())?
            .as_ref()
        {
            process.kill()?;
        }
        Ok(())
    }
}

pub fn looks_like_windows_shell_prompt(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.starts_with("PS ") && trimmed.contains('>') {
        return true;
    }
    if trimmed.starts_with("PS>") {
        return true;
    }
    let bytes = trimmed.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
        && trimmed.contains('>')
}

fn cursor_line(terminal: &Term<EventProxy>) -> String {
    let grid = terminal.grid();
    let line = grid.cursor.point.line;
    let mut text = String::with_capacity(grid.columns());
    for col in 0..grid.columns() {
        let cell = &grid[line][Column(col)];
        if cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            continue;
        }
        text.push(cell.c);
    }
    text.trim().to_string()
}

fn disarm_stale_input_modes(terminal: &mut Term<EventProxy>) {
    <Term<EventProxy> as Handler>::pop_keyboard_modes(terminal, u16::MAX);
    <Term<EventProxy> as Handler>::set_keyboard_mode(
        terminal,
        KeyboardModes::NO_MODE,
        KeyboardModesApplyBehavior::Replace,
    );
    for mode in [
        NamedPrivateMode::CursorKeys,
        NamedPrivateMode::BracketedPaste,
        NamedPrivateMode::ReportMouseClicks,
        NamedPrivateMode::ReportCellMouseMotion,
        NamedPrivateMode::ReportAllMouseMotion,
        NamedPrivateMode::Utf8Mouse,
        NamedPrivateMode::SgrMouse,
    ] {
        <Term<EventProxy> as Handler>::unset_private_mode(terminal, PrivateMode::from(mode));
    }
}

/// Characters that Windows `System32\conhost.exe` ConPTY mangles into a `VK_MENU`
/// release-only (`bKeyDown == 0`) Alt-Numpad `KEY_EVENT_RECORD` when written as raw
/// UTF-8 to the PTY input pipe.
///
/// Clients that ignore `bKeyDown == 0` (notably `agy.exe` and Windows PowerShell 5.1)
/// silently drop these symbols — including Chinese typographic quotes (`“”`, `‘’`),
/// em-dash (`—`), ellipsis (`…`), degree (`°`), arrows, and math/box symbols — unless
/// delivered via explicit Win32 Input Mode key events (`CSI 0;0;<utf16>;1;0;1_`).
#[cfg(windows)]
fn needs_conpty_win32_key_encoding(ch: char) -> bool {
    let cp = ch as u32;
    (0x00A0..=0x00BF).contains(&cp)
        || matches!(cp, 0x00D7 | 0x00F7 | 0x303F | 0xFF5F)
        || (0x2000..=0x2BFF).contains(&cp)
}

fn encode_conpty_unicode_text(text: &str) -> String {
    #[cfg(windows)]
    {
        use std::fmt::Write as _;
        if !text.chars().any(needs_conpty_win32_key_encoding) {
            return text.to_owned();
        }
        let mut out = String::with_capacity(text.len() + 32);
        for ch in text.chars() {
            if needs_conpty_win32_key_encoding(ch) {
                let cp = ch as u32;
                let _ = write!(out, "\x1b[0;0;{cp};1;0;1_\x1b[0;0;{cp};0;0;1_");
            } else {
                out.push(ch);
            }
        }
        out
    }
    #[cfg(not(windows))]
    {
        text.to_owned()
    }
}

fn prepare_text_input(terminal: &mut Term<EventProxy>, text: &str) -> String {
    #[cfg(windows)]
    {
        if !text.chars().any(needs_conpty_win32_key_encoding) {
            return text.to_owned();
        }
        if terminal.mode().contains(TermMode::BRACKETED_PASTE)
            && !terminal.mode().contains(TermMode::ALT_SCREEN)
            && looks_like_windows_shell_prompt(&cursor_line(terminal))
        {
            disarm_stale_input_modes(terminal);
        }
        if terminal.mode().contains(TermMode::BRACKETED_PASTE) {
            // Strip any stray ESC before wrapping in bracketed paste so committed text
            // cannot prematurely close `\x1b[200~...\x1b[201~`. TUIs such as agy.exe
            // otherwise misinterpret standalone U+201C ('“') / U+2018 ('‘') key events
            // as keybindings instead of text.
            let sanitized = text.replace('\x1b', "");
            let encoded = encode_conpty_unicode_text(&sanitized);
            format!("\x1b[200~{encoded}\x1b[201~")
        } else {
            encode_conpty_unicode_text(text)
        }
    }
    #[cfg(not(windows))]
    {
        let _ = terminal;
        text.to_owned()
    }
}

fn prepare_paste(terminal: &mut Term<EventProxy>, text: &str) -> String {
    if terminal.mode().contains(TermMode::BRACKETED_PASTE)
        && !terminal.mode().contains(TermMode::ALT_SCREEN)
        && looks_like_windows_shell_prompt(&cursor_line(terminal))
    {
        disarm_stale_input_modes(terminal);
    }
    if terminal.mode().contains(TermMode::BRACKETED_PASTE) {
        let encoded = encode_conpty_unicode_text(text);
        format!("\x1b[200~{encoded}\x1b[201~")
    } else {
        encode_conpty_unicode_text(&text.replace('\n', "\r"))
    }
}

fn terminal_modes(mode: TermMode) -> TerminalModes {
    TerminalModes {
        app_cursor: mode.contains(TermMode::APP_CURSOR),
        bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
        mouse_reporting: mode.intersects(TermMode::MOUSE_MODE),
        sgr_mouse: mode.contains(TermMode::SGR_MOUSE),
        mouse_motion: mode.contains(TermMode::MOUSE_MOTION),
        mouse_drag: mode.contains(TermMode::MOUSE_DRAG),
        alternate_screen: mode.contains(TermMode::ALT_SCREEN),
        kitty_keyboard: mode.intersects(TermMode::KITTY_KEYBOARD_PROTOCOL),
        kitty_report_all_keys: mode.contains(TermMode::REPORT_ALL_KEYS_AS_ESC),
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        if let Ok(mut process) = self.process.lock() {
            process.take();
        }
        if let Some(thread) = self.reader_thread.take() {
            let _ = thread.join();
        }
        if let Some(thread) = self.monitor_thread.take() {
            let _ = thread.join();
        }
    }
}

fn render_snapshot(terminal: &Term<EventProxy>, title: Option<String>) -> RenderSnapshot {
    let grid = terminal.grid();
    let columns = grid.columns();
    let rows = grid.screen_lines();
    let mut cells = Vec::with_capacity(rows);
    for row in 0..rows {
        let line = Line(row as i32 - grid.display_offset() as i32);
        let mut cells_row = Vec::with_capacity(columns);
        for column in 0..columns {
            cells_row.push(snapshot_cell(&grid[line][Column(column)]));
        }
        cells.push(cells_row);
    }
    let cursor = grid.cursor.point;
    let selection_range = terminal
        .selection
        .as_ref()
        .and_then(|selection| selection.to_range(terminal))
        .map(|range| SelectionRangeSnapshot {
            start_line: range.start.line.0,
            start_column: range.start.column.0,
            end_line: range.end.line.0,
            end_column: range.end.column.0,
            block: range.is_block,
        });
    RenderSnapshot {
        columns,
        rows,
        cells,
        cursor: CursorSnapshot {
            column: cursor.column.0,
            line: cursor.line.0 + grid.display_offset() as i32,
            shape: terminal.cursor_style().shape,
            visible: terminal.mode().contains(TermMode::SHOW_CURSOR),
        },
        title,
        alternate_screen: terminal.mode().contains(TermMode::ALT_SCREEN),
        display_offset: grid.display_offset(),
        scrollback_lines: grid.total_lines().saturating_sub(rows),
        selection: terminal.selection_to_string(),
        selection_range,
    }
}

fn extract_cursor_region_lines(
    terminal: &Term<EventProxy>,
    center_line: i32,
    radius: usize,
) -> Vec<CursorLineInfo> {
    let grid = terminal.grid();
    let rows = grid.screen_lines() as i32;
    let cols = grid.columns();
    if rows <= 0 || cols == 0 || center_line < 0 || center_line >= rows {
        return Vec::new();
    }
    let r = radius.min(rows as usize) as i32;
    let start = (center_line - r).max(0);
    let end = (center_line + r).min(rows - 1);
    let min_bg_cells = (cols / 2).max(4);
    let mut out = Vec::with_capacity((end - start + 1) as usize);
    for line_idx in start..=end {
        let line = Line(line_idx);
        let mut cells = Vec::with_capacity(cols);
        let mut bg_counts: Vec<(ColorSnapshot, usize)> = Vec::new();
        for col in 0..cols {
            let cell = &grid[line][Column(col)];
            if let Some(bg) = color_snapshot(cell.bg) {
                if let Some((_, count)) = bg_counts.iter_mut().find(|(c, _)| *c == bg) {
                    *count += 1;
                } else if bg_counts.len() < 8 {
                    bg_counts.push((bg, 1));
                }
            }
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let span = if cell.flags.contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };
            cells.push((cell.c, col, span));
        }
        let wrapped_to_next = grid[line][Column(cols - 1)]
            .flags
            .contains(Flags::WRAPLINE);
        let dominant_bg = bg_counts
            .into_iter()
            .max_by_key(|&(_, count)| count)
            .and_then(|(bg, count)| (count >= min_bg_cells).then_some(bg));
        out.push(CursorLineInfo {
            line: line_idx,
            columns: cols,
            cells,
            wrapped_to_next,
            dominant_bg,
        });
    }
    out
}

fn scroll_terminal_to_top(terminal: &mut Term<EventProxy>) {
    let history = terminal.grid().history_size().min(i32::MAX as usize) as i32;
    terminal.scroll_display(Scroll::Delta(history));
}

fn dump_terminal_text(terminal: &Term<EventProxy>) -> String {
    let grid = terminal.grid();
    let history = grid.history_size().min(i32::MAX as usize) as i32;
    let rows = grid.screen_lines().min(i32::MAX as usize) as i32;
    let columns = grid.columns();
    let mut lines = Vec::with_capacity(history as usize + rows as usize);
    for line_index in -history..rows {
        let line = Line(line_index);
        let mut text = String::with_capacity(columns);
        for column in 0..columns {
            let cell = &grid[line][Column(column)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            text.push(cell.c);
            text.extend(cell.zerowidth().unwrap_or_default().iter().copied());
        }
        lines.push(text.trim_end().to_owned());
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines.join("\n")
}

fn snapshot_cell(cell: &Cell) -> CellSnapshot {
    CellSnapshot {
        character: cell.c,
        combining: cell.zerowidth().unwrap_or_default().to_vec(),
        wide: cell.flags.contains(Flags::WIDE_CHAR),
        foreground: color_snapshot(cell.fg),
        background: color_snapshot(cell.bg),
        fg_ansi: ansi_index(cell.fg),
        bg_ansi: ansi_index(cell.bg),
        wide_char_spacer: cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER),
        bold: cell.flags.contains(Flags::BOLD),
        italic: cell.flags.contains(Flags::ITALIC),
        underline: cell.flags.intersects(Flags::ALL_UNDERLINES),
        inverse: cell.flags.contains(Flags::INVERSE),
    }
}

fn ansi_index(color: Color) -> Option<u8> {
    match color {
        Color::Indexed(index) if index < 16 => Some(index),
        Color::Named(named) => match named {
            NamedColor::Black | NamedColor::DimBlack => Some(0),
            NamedColor::Red | NamedColor::DimRed => Some(1),
            NamedColor::Green | NamedColor::DimGreen => Some(2),
            NamedColor::Yellow | NamedColor::DimYellow => Some(3),
            NamedColor::Blue | NamedColor::DimBlue => Some(4),
            NamedColor::Magenta | NamedColor::DimMagenta => Some(5),
            NamedColor::Cyan | NamedColor::DimCyan => Some(6),
            NamedColor::White | NamedColor::DimWhite => Some(7),
            NamedColor::BrightBlack => Some(8),
            NamedColor::BrightRed => Some(9),
            NamedColor::BrightGreen => Some(10),
            NamedColor::BrightYellow => Some(11),
            NamedColor::BrightBlue => Some(12),
            NamedColor::BrightMagenta => Some(13),
            NamedColor::BrightCyan => Some(14),
            NamedColor::BrightWhite => Some(15),
            _ => None,
        },
        _ => None,
    }
}

fn color_snapshot(color: Color) -> Option<ColorSnapshot> {
    match color {
        Color::Spec(Rgb { r, g, b }) => Some(ColorSnapshot { r, g, b }),
        Color::Indexed(index) => Some(indexed_color(index)),
        Color::Named(named) => named_color(named),
    }
}

fn named_color(color: NamedColor) -> Option<ColorSnapshot> {
    let index = match color {
        NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::DimForeground
        | NamedColor::Background => return None,
        NamedColor::Cursor => return None,
        NamedColor::DimBlack
        | NamedColor::DimRed
        | NamedColor::DimGreen
        | NamedColor::DimYellow
        | NamedColor::DimBlue
        | NamedColor::DimMagenta
        | NamedColor::DimCyan
        | NamedColor::DimWhite
        | NamedColor::Black
        | NamedColor::Red
        | NamedColor::Green
        | NamedColor::Yellow
        | NamedColor::Blue
        | NamedColor::Magenta
        | NamedColor::Cyan
        | NamedColor::White
        | NamedColor::BrightBlack
        | NamedColor::BrightRed
        | NamedColor::BrightGreen
        | NamedColor::BrightYellow
        | NamedColor::BrightBlue
        | NamedColor::BrightMagenta
        | NamedColor::BrightCyan
        | NamedColor::BrightWhite => color as u8,
    };
    Some(indexed_color(index))
}

fn indexed_color(index: u8) -> ColorSnapshot {
    const ANSI: [[u8; 3]; 16] = [
        [0, 0, 0],
        [205, 0, 0],
        [0, 205, 0],
        [205, 205, 0],
        [0, 0, 238],
        [205, 0, 205],
        [0, 205, 205],
        [229, 229, 229],
        [127, 127, 127],
        [255, 0, 0],
        [0, 255, 0],
        [255, 255, 0],
        [92, 92, 255],
        [255, 0, 255],
        [0, 255, 255],
        [255, 255, 255],
    ];
    if index < 16 {
        let [r, g, b] = ANSI[index as usize];
        return ColorSnapshot { r, g, b };
    }
    if index < 232 {
        let value = index - 16;
        let red = value / 36;
        let green = (value % 36) / 6;
        let blue = value % 6;
        let scale = |value| if value == 0 { 0 } else { value * 40 + 55 };
        return ColorSnapshot {
            r: scale(red),
            g: scale(green),
            b: scale(blue),
        };
    }
    let value = 8 + (index.saturating_sub(232)) * 10;
    ColorSnapshot {
        r: value,
        g: value,
        b: value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cm_pty::shell::PtySpawnSpec;

    #[test]
    fn terminal_resize_handle_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<TerminalResizeHandle>();
    }

    #[cfg(windows)]
    #[test]
    fn content_generation_advances_for_selection_scroll_reset_and_resize() {
        let session = TerminalSession::spawn(PtySpawnSpec::new("cmd.exe"), 80, 24).unwrap();
        let mut generation = session.generation();

        session
            .set_selection(
                Point::new(Line(0), Column(0)),
                Point::new(Line(0), Column(4)),
            )
            .unwrap();
        assert!(session.generation() > generation);
        generation = session.generation();

        session.scroll_display(1).unwrap();
        assert!(session.generation() > generation);
        generation = session.generation();

        session.reset_terminal_state().unwrap();
        assert!(session.generation() > generation);
        generation = session.generation();

        session.resize(82, 25).unwrap();
        assert!(session.generation() > generation);
    }

    #[cfg(windows)]
    #[test]
    fn terminal_resize_handle_skips_stale_sequences_and_applies_latest() {
        let session = TerminalSession::spawn(PtySpawnSpec::new("cmd.exe"), 80, 24).unwrap();
        let handle = session.resize_handle();
        let stale = handle.next_seq();
        let latest = handle.next_seq();

        assert!(!handle.is_latest(stale));
        assert!(!handle.apply_if_latest(stale, 90, 27).unwrap());
        assert!(handle.is_latest(latest));
        assert!(handle.apply_if_latest(latest, 90, 27).unwrap());
        let snapshot = session.snapshot().unwrap();
        assert_eq!((snapshot.columns, snapshot.rows), (90, 27));
    }

    #[cfg(windows)]
    #[test]
    fn real_cmd_output_reaches_ansi_grid_and_exits() {
        let mut spec = PtySpawnSpec::new("cmd.exe");
        spec.args = vec!["/D".into(), "/C".into(), "echo ANSI_OK".into()];
        let session = TerminalSession::spawn(spec, 80, 24).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snapshot = session.snapshot().unwrap();
            let text: String = snapshot
                .cells
                .iter()
                .flat_map(|row| row.iter().map(|cell| cell.character))
                .collect();
            if text.contains("ANSI_OK") {
                break;
            }
            assert!(Instant::now() < deadline, "ANSI_OK not found: {text:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            session.wait_for_exit(Duration::from_secs(2)),
            SessionState::Exited(Some(0))
        );
    }

    #[test]
    fn ansi_parser_populates_snapshot_text_colors_and_selection() {
        let events = Arc::new(Mutex::new(SessionEvents::default()));
        let proxy = EventProxy {
            events: Arc::clone(&events),
            wake: None,
        };
        let size = alacritty_terminal::term::test::TermSize::new(24, 4);
        let mut terminal = Term::new(
            Config {
                scrolling_history: 8,
                ..Config::default()
            },
            &size,
            proxy,
        );
        let mut parser: alacritty_terminal::vte::ansi::Processor<
            alacritty_terminal::vte::ansi::StdSyncHandler,
        > = alacritty_terminal::vte::ansi::Processor::new();
        parser.advance(
            &mut terminal,
            b"\x1b]2;M2-test\x07\x1b[31mANSI_OK\x1b[0m\r\n\xe4\xb8\xad",
        );
        terminal.selection = Some(Selection::new(
            SelectionType::Simple,
            Point::new(Line(0), Column(0)),
            Side::Left,
        ));
        if let Some(selection) = terminal.selection.as_mut() {
            selection.update(Point::new(Line(0), Column(6)), Side::Right);
        }
        let snapshot = render_snapshot(&terminal, events.lock().unwrap().title.clone());
        let text: String = snapshot
            .cells
            .iter()
            .flat_map(|row| row.iter().map(|cell| cell.character))
            .collect();
        assert!(text.contains("ANSI_OK"), "grid text: {text:?}");
        assert_eq!(snapshot.title.as_deref(), Some("M2-test"));
        assert!(!snapshot.alternate_screen);
        assert!(snapshot.selection_range.is_some());
        let red = snapshot
            .cells
            .iter()
            .flatten()
            .find(|cell| cell.character == 'A')
            .unwrap();
        assert_eq!(red.foreground, Some(ColorSnapshot { r: 205, g: 0, b: 0 }));
        assert!(
            snapshot
                .cells
                .iter()
                .flatten()
                .any(|cell| cell.wide_char_spacer)
        );
        parser.advance(&mut terminal, b"\x1b[?1049hALT");
        assert!(render_snapshot(&terminal, None).alternate_screen);
    }

    #[test]
    fn dump_all_text_and_scroll_to_top_include_scrollback_and_trim_trailing_whitespace() {
        let events = Arc::new(Mutex::new(SessionEvents::default()));
        let proxy = EventProxy {
            events: Arc::clone(&events),
            wake: None,
        };
        let size = alacritty_terminal::term::test::TermSize::new(24, 4);
        let mut terminal = Term::new(
            Config {
                scrolling_history: 16,
                ..Config::default()
            },
            &size,
            proxy,
        );
        let mut parser: alacritty_terminal::vte::ansi::Processor<
            alacritty_terminal::vte::ansi::StdSyncHandler,
        > = alacritty_terminal::vte::ansi::Processor::new();
        parser.advance(
            &mut terminal,
            "first row   \r\n\r\nthird row  \r\nfourth row\r\nfifth row\r\nsixth row 中文 e\u{301}\r\n\r\n".as_bytes(),
        );
        assert!(terminal.grid().history_size() > 0);

        let dumped = dump_terminal_text(&terminal);
        assert!(dumped.contains("first row\n\nthird row"), "{dumped:?}");
        assert!(dumped.contains("fifth row\nsixth row 中文 e\u{301}"), "{dumped:?}");
        assert!(!dumped.ends_with('\n'));
        assert!(!dumped.lines().any(|line| line.ends_with(' ')));

        terminal.scroll_display(Scroll::Bottom);
        assert_eq!(terminal.grid().display_offset(), 0);
        scroll_terminal_to_top(&mut terminal);
        assert_eq!(
            terminal.grid().display_offset(),
            terminal.grid().history_size()
        );
    }

    #[test]
    fn indexed_color_palette_maps_to_rgb() {
        let snapshot = indexed_color(196);
        assert_eq!(snapshot, ColorSnapshot { r: 255, g: 0, b: 0 });
    }

    #[test]
    fn reports_input_modes_for_keyboard_and_mouse_encoding() {
        let modes = terminal_modes(
            TermMode::APP_CURSOR
                | TermMode::BRACKETED_PASTE
                | TermMode::MOUSE_REPORT_CLICK
                | TermMode::SGR_MOUSE
                | TermMode::ALT_SCREEN
                | TermMode::DISAMBIGUATE_ESC_CODES,
        );
        assert!(modes.app_cursor);
        assert!(modes.bracketed_paste);
        assert!(modes.mouse_reporting);
        assert!(modes.sgr_mouse);
        assert!(modes.alternate_screen);
        assert!(modes.kitty_keyboard);
        assert!(!modes.kitty_report_all_keys);
    }

    #[test]
    fn recognizes_windows_shell_prompts_and_rejects_tui_prompts() {
        for prompt in [
            r"PS E:\Dev\tools\cli-managerv2>",
            r" PS C:\Users\foo> dir ",
            "PS>",
            r"C:\Users\foo>",
            "E:/Dev> cargo test",
        ] {
            assert!(looks_like_windows_shell_prompt(prompt), "{prompt:?}");
        }
        for prompt in ["", "PS", "> ", "❯ ", "› ", "> quote", "PSReadLine> ", "C:foo>"] {
            assert!(!looks_like_windows_shell_prompt(prompt), "{prompt:?}");
        }
    }

    #[test]
    fn paste_wrapper_is_disarmed_at_a_bare_windows_shell_prompt() {
        let events = Arc::new(Mutex::new(SessionEvents::default()));
        let proxy = EventProxy {
            events: Arc::clone(&events),
            wake: None,
        };
        let size = alacritty_terminal::term::test::TermSize::new(50, 6);
        let mut terminal = Term::new(
            Config {
                scrolling_history: 8,
                kitty_keyboard: true,
                ..Config::default()
            },
            &size,
            proxy,
        );
        let mut parser: alacritty_terminal::vte::ansi::Processor<
            alacritty_terminal::vte::ansi::StdSyncHandler,
        > = alacritty_terminal::vte::ansi::Processor::new();
        parser.advance(
            &mut terminal,
            b"PS E:\\Dev\\cli>\x1b[?2004h\x1b[?1000h\x1b[?1h\x1b[>1u",
        );
        assert!(terminal.mode().contains(TermMode::BRACKETED_PASTE));
        assert!(terminal.mode().intersects(TermMode::KITTY_KEYBOARD_PROTOCOL));
        assert!(terminal.mode().intersects(TermMode::MOUSE_MODE));
        assert!(terminal.mode().contains(TermMode::APP_CURSOR));

        let payload = prepare_paste(&mut terminal, "line one\nline two");
        assert_eq!(payload, "line one\rline two");
        assert!(!terminal.mode().contains(TermMode::BRACKETED_PASTE));
        assert!(!terminal.mode().intersects(TermMode::KITTY_KEYBOARD_PROTOCOL));
        assert!(!terminal.mode().intersects(TermMode::MOUSE_MODE));
        assert!(!terminal.mode().contains(TermMode::APP_CURSOR));
    }

    #[test]
    fn terminal_reset_clears_alt_screen_input_modes_and_selection() {
        let events = Arc::new(Mutex::new(SessionEvents::default()));
        let proxy = EventProxy {
            events: Arc::clone(&events),
            wake: None,
        };
        let size = alacritty_terminal::term::test::TermSize::new(50, 6);
        let mut terminal = Term::new(
            Config {
                scrolling_history: 8,
                kitty_keyboard: true,
                ..Config::default()
            },
            &size,
            proxy,
        );
        let mut parser: alacritty_terminal::vte::ansi::Processor<
            alacritty_terminal::vte::ansi::StdSyncHandler,
        > = alacritty_terminal::vte::ansi::Processor::new();
        parser.advance(
            &mut terminal,
            b"screen text\x1b[?1049h\x1b[?2004h\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h\x1b[?1h\x1b[>1u",
        );
        terminal.selection = Some(Selection::new(
            SelectionType::Simple,
            Point::new(Line(0), Column(0)),
            Side::Left,
        ));
        assert!(terminal.mode().contains(TermMode::ALT_SCREEN));
        assert!(terminal.selection.is_some());

        <Term<EventProxy> as Handler>::reset_state(&mut terminal);

        assert!(!terminal.mode().contains(TermMode::ALT_SCREEN));
        assert!(!terminal.mode().contains(TermMode::BRACKETED_PASTE));
        assert!(!terminal.mode().contains(TermMode::APP_CURSOR));
        assert!(!terminal.mode().intersects(TermMode::MOUSE_MODE));
        assert!(!terminal.mode().intersects(TermMode::KITTY_KEYBOARD_PROTOCOL));
        assert!(terminal.selection.is_none());
    }

    #[test]
    fn initial_reply_suppression_drains_replies_without_replay() {
        let mut events = SessionEvents {
            replies: vec!["old reply".into()],
            ..SessionEvents::default()
        };
        assert!(
            events
                .take_replies(Duration::from_millis(100), Duration::from_millis(350))
                .is_empty()
        );
        assert!(events.replies.is_empty());
        events.replies.push("live reply".into());
        assert_eq!(
            events.take_replies(Duration::from_millis(351), Duration::from_millis(350)),
            ["live reply"]
        );
    }

    #[test]
    fn kitty_keyboard_protocol_push_and_pop_tracks_active_state() {
        let events = Arc::new(Mutex::new(SessionEvents::default()));
        let proxy = EventProxy {
            events: Arc::clone(&events),
            wake: None,
        };
        let size = alacritty_terminal::term::test::TermSize::new(80, 24);
        let mut terminal = Term::new(
            Config {
                scrolling_history: 16,
                kitty_keyboard: true,
                ..Config::default()
            },
            &size,
            proxy,
        );
        let mut parser: alacritty_terminal::vte::ansi::Processor<
            alacritty_terminal::vte::ansi::StdSyncHandler,
        > = alacritty_terminal::vte::ansi::Processor::new();

        assert!(!terminal_modes(*terminal.mode()).kitty_keyboard);
        parser.advance(&mut terminal, b"\x1b[>1u");
        assert!(terminal_modes(*terminal.mode()).kitty_keyboard);
        parser.advance(&mut terminal, b"\x1b[<u");
        assert!(!terminal_modes(*terminal.mode()).kitty_keyboard);
    }

    #[test]
    fn timeline_abs_anchor_scrolls_back_after_output_enters_scrollback() {
        let events = Arc::new(Mutex::new(SessionEvents::default()));
        let proxy = EventProxy {
            events: Arc::clone(&events),
            wake: None,
        };
        let size = alacritty_terminal::term::test::TermSize::new(40, 8);
        let mut terminal = Term::new(
            Config {
                scrolling_history: 200,
                ..Config::default()
            },
            &size,
            proxy,
        );
        let mut parser: alacritty_terminal::vte::ansi::Processor<
            alacritty_terminal::vte::ansi::StdSyncHandler,
        > = alacritty_terminal::vte::ansi::Processor::new();

        // Simulate prompt at row 2 while history == 0
        parser.advance(&mut terminal, b"line 0\r\nline 1\r\n> cargo test unique_anchor");
        let recorded_abs =
            terminal.grid().history_size() as i64 + terminal.grid().cursor.point.line.0 as i64;
        assert_eq!(recorded_abs, 2);

        // Push 40 lines of output so the prompt scrolls well into scrollback history
        for i in 0..40 {
            let s = format!("\r\noutput row {i}");
            parser.advance(&mut terminal, s.as_bytes());
        }
        let history = terminal.grid().history_size() as i64;
        assert!(history >= 30);
        let expected_grid_line = (recorded_abs - history) as i32;
        assert!(expected_grid_line < 0);

        let rows = terminal.grid().screen_lines() as i32;
        let desired_top = (expected_grid_line - rows / 4).clamp(-(history as i32), 0);
        let desired_offset = (-desired_top).clamp(0, history as i32) as usize;
        terminal.scroll_display(Scroll::Delta(desired_offset as i32));
        assert!(terminal.grid().display_offset() >= 25);
        let snap = render_snapshot(&terminal, None);
        let visible_text: String = snap
            .cells
            .iter()
            .flat_map(|r| r.iter().map(|c| c.character))
            .collect();
        assert!(
            visible_text.contains("unique_anchor"),
            "expected prompt in viewport after jump, got: {visible_text:?}"
        );
    }

    #[test]
    fn chinese_double_quotes_render_and_select_cleanly_in_utf8_grid() {
        let events = Arc::new(Mutex::new(SessionEvents::default()));
        let proxy = EventProxy {
            events: Arc::clone(&events),
            wake: None,
        };
        let size = alacritty_terminal::term::test::TermSize::new(40, 6);
        let mut terminal = Term::new(Config::default(), &size, proxy);
        let mut parser: alacritty_terminal::vte::ansi::Processor<
            alacritty_terminal::vte::ansi::StdSyncHandler,
        > = alacritty_terminal::vte::ansi::Processor::new();

        parser.advance(&mut terminal, "输出：“中文引号测试”".as_bytes());
        terminal.selection = Some(Selection::new(
            SelectionType::Lines,
            Point::new(Line(0), Column(0)),
            Side::Left,
        ));
        let selected = terminal.selection_to_string().unwrap_or_default();
        assert!(
            selected.contains("“中文引号测试”"),
            "expected full Chinese double quotes in grid selection, got: {selected:?}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn conpty_text_and_paste_encode_chinese_quotes_without_breaking_ascii_cjk_or_emoji() {
        let events = Arc::new(Mutex::new(SessionEvents::default()));
        let proxy = EventProxy {
            events: Arc::clone(&events),
            wake: None,
        };
        let size = alacritty_terminal::term::test::TermSize::new(50, 6);
        let mut terminal = Term::new(Config::default(), &size, proxy);
        let mut parser: alacritty_terminal::vte::ansi::Processor<
            alacritty_terminal::vte::ansi::StdSyncHandler,
        > = alacritty_terminal::vte::ansi::Processor::new();

        // Plain ASCII, CJK characters/punctuation, and non-BMP emojis pass through untouched.
        assert_eq!(prepare_text_input(&mut terminal, "hello"), "hello");
        assert_eq!(prepare_text_input(&mut terminal, "中文，。《》😀"), "中文，。《》😀");

        // Without bracketed paste (e.g. pwsh / powershell 5.1 / cmd / git bash),
        // ConPTY OEM-mangled quotes use Win32 Input Mode press+release without \x1b[200~.
        let plain_quotes = prepare_text_input(&mut terminal, "“中”‘测’—…°");
        assert!(!plain_quotes.starts_with("\x1b[200~"));
        assert!(plain_quotes.contains("\x1b[0;0;8220;1;0;1_\x1b[0;0;8220;0;0;1_"));
        assert!(plain_quotes.contains("中"));
        assert!(plain_quotes.contains("\x1b[0;0;8221;1;0;1_\x1b[0;0;8221;0;0;1_"));
        assert!(plain_quotes.contains("\x1b[0;0;8216;1;0;1_\x1b[0;0;8216;0;0;1_"));
        assert!(plain_quotes.contains("\x1b[0;0;8217;1;0;1_\x1b[0;0;8217;0;0;1_"));
        assert!(plain_quotes.contains("\x1b[0;0;8212;1;0;1_\x1b[0;0;8212;0;0;1_"));
        assert!(plain_quotes.contains("\x1b[0;0;8230;1;0;1_\x1b[0;0;8230;0;0;1_"));
        assert!(plain_quotes.contains("\x1b[0;0;176;1;0;1_\x1b[0;0;176;0;0;1_"));

        // With bracketed paste active (e.g. agy / codex), special-char commits wrap in
        // \x1b[200~...\x1b[201~ so TUI keybindings never hijack U+201C ('“') / U+2018 ('‘').
        parser.advance(&mut terminal, b"\x1b[?2004h");
        assert_eq!(
            prepare_text_input(&mut terminal, "“"),
            "\x1b[200~\x1b[0;0;8220;1;0;1_\x1b[0;0;8220;0;0;1_\x1b[201~"
        );
        // Paste also encodes quotes inside the active bracketed paste wrapper.
        let pasted = prepare_paste(&mut terminal, "A“中”B");
        assert_eq!(
            pasted,
            "\x1b[200~A\x1b[0;0;8220;1;0;1_\x1b[0;0;8220;0;0;1_中\x1b[0;0;8221;1;0;1_\x1b[0;0;8221;0;0;1_B\x1b[201~"
        );

        // At a bare Windows shell prompt, stale bracketed paste is disarmed so \x1b[200~ never leaks.
        parser.advance(&mut terminal, b"PS E:\\Dev\\cli>");
        let shell_quote = prepare_text_input(&mut terminal, "“");
        assert_eq!(shell_quote, "\x1b[0;0;8220;1;0;1_\x1b[0;0;8220;0;0;1_");
        assert!(!terminal.mode().contains(TermMode::BRACKETED_PASTE));
    }

    #[test]
    fn cursor_region_lines_reports_wrapline_and_dominant_shaded_background() {
        let events = Arc::new(Mutex::new(SessionEvents::default()));
        let proxy = EventProxy {
            events: Arc::clone(&events),
            wake: None,
        };
        let size = alacritty_terminal::term::test::TermSize::new(20, 6);
        let mut terminal = Term::new(Config::default(), &size, proxy);
        let mut parser: alacritty_terminal::vte::ansi::Processor<
            alacritty_terminal::vte::ansi::StdSyncHandler,
        > = alacritty_terminal::vte::ansi::Processor::new();

        // Row 0 wraps onto row 1 (24 chars on 20-col screen)
        parser.advance(&mut terminal, b"12345678901234567890abcd\r\n");
        // Row 2 has a shaded RGB background (34, 40, 49) filling the full width
        parser.advance(&mut terminal, b"\x1b[48;2;34;40;49m> shaded input      \x1b[0m\r\n");
        parser.advance(&mut terminal, b"status line");

        let lines = extract_cursor_region_lines(&terminal, 2, 4);
        assert!(lines[0].wrapped_to_next);
        assert!(!lines[1].wrapped_to_next);
        assert_eq!(lines[0].dominant_bg, None);
        assert_eq!(
            lines[2].dominant_bg,
            Some(ColorSnapshot { r: 34, g: 40, b: 49 })
        );
        assert_eq!(lines[3].dominant_bg, None);
    }
}
