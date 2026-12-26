#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cli;
mod i18n;
mod modals;
mod sidebar;
mod state;
mod ui;
mod updater;
mod win_ime;
mod workspace;

use std::{
    cell::{Cell, RefCell},
    process::ExitCode,
    rc::Rc,
};
#[cfg(windows)]
use std::hash::{Hash, Hasher};

use gpui::{AppContext, Application, TitlebarOptions, WindowBounds, WindowOptions, px, size};

use cli::LaunchOptions;
use ui::AppView;

fn main() -> ExitCode {
    let options = match LaunchOptions::parse(std::env::args_os().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            attach_parent_console();
            eprintln!("{error}\nUsage: clideck [--data-dir <PATH>] [--smoke-test-ms <N>]");
            return ExitCode::from(2);
        }
    };

    if options.help {
        attach_parent_console();
        println!("Usage: clideck [--data-dir <PATH>] [--smoke-test-ms <N>] [-h|--help] [-V|--version]");
        return ExitCode::SUCCESS;
    }
    if options.version {
        attach_parent_console();
        println!("clideck {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }

    let _single_instance = if options.smoke_test_ms.is_none() {
        match acquire_single_instance(options.data_dir.as_deref()) {
            Ok(Some(guard)) => Some(guard),
            Ok(None) => return ExitCode::SUCCESS,
            Err(error) => {
                attach_parent_console();
                eprintln!("failed to initialize single-instance guard: {error}");
                show_startup_error("CliDeck failed to start", &error);
                return ExitCode::FAILURE;
            }
        }
    } else {
        None
    };

    let state = match state::AppState::load(options.data_dir.as_deref()) {
        Ok(state) => state,
        Err(error) => {
            attach_parent_console();
            eprintln!("failed to load workspace: {error}");
            show_startup_error("CliDeck failed to start", &error);
            return ExitCode::FAILURE;
        }
    };
    i18n::set_locale(&state.settings.language);

    let smoke_test_ms = options.smoke_test_ms;
    let smoke_completed = Rc::new(Cell::new(false));
    let smoke_result = smoke_completed.clone();
    let startup_error = Rc::new(RefCell::new(None));
    let window_error = startup_error.clone();

    Application::new()
        .with_assets(ui::icons::EmbeddedAssets)
        .run(move |cx| {
            ui::bind_keys(cx);
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let window_options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(size(px(1200.0), px(760.0)), cx)),
                window_min_size: Some(size(px(800.0), px(500.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some("CliDeck".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                focus: smoke_test_ms.is_none(),
                ..Default::default()
            };

            let window = cx.open_window(window_options, move |window, cx| {
                cx.new(|cx| AppView::new(state, smoke_test_ms, smoke_completed, window, cx))
            });

            if let Err(error) = window {
                *window_error.borrow_mut() =
                    Some(format!("failed to create GPUI window: {error:#}"));
                cx.quit();
            } else if smoke_test_ms.is_none() {
                cx.activate(true);
            }
        });

    if let Some(error) = startup_error.borrow().as_ref() {
        attach_parent_console();
        eprintln!("{error}");
        show_startup_error("CliDeck failed to start", error);
        return ExitCode::FAILURE;
    }
    if smoke_test_ms.is_some() && !smoke_result.get() {
        eprintln!("smoke test ended before the rendered window completed its exit timer");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}

#[cfg(windows)]
fn acquire_single_instance(data_dir: Option<&std::path::Path>) -> Result<Option<SingleInstanceGuard>, String> {
    let paths = cm_core::settings::AppPaths::resolve(data_dir).map_err(|error| error.to_string())?;
    let name = single_instance_mutex_name(&paths.data_dir)?;
    let guard = create_single_instance_guard(&name)?;
    if guard.is_none() {
        activate_existing_window();
    }
    Ok(guard)
}

struct SingleInstanceGuard {
    #[cfg(windows)]
    handle: isize,
}

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle); }
    }
}

#[cfg(windows)]
fn single_instance_mutex_name(data_dir: &std::path::Path) -> Result<String, String> {
    std::fs::create_dir_all(data_dir).map_err(|error| format!("Cannot create data directory: {error}"))?;
    let directory = std::fs::canonicalize(data_dir).map_err(|error| format!("Cannot normalize data directory: {error}"))?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    directory.to_string_lossy().to_lowercase().hash(&mut hasher);
    Ok(format!("Local\\CliDeck-{:016x}", hasher.finish()))
}

#[cfg(windows)]
fn create_single_instance_guard(name: &str) -> Result<Option<SingleInstanceGuard>, String> {
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt};
    const ERROR_ALREADY_EXISTS: u32 = 183;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(attributes: *mut std::ffi::c_void, initial_owner: i32, name: *const u16) -> isize;
        fn GetLastError() -> u32;
    }
    let wide: Vec<u16> = OsStr::new(name).encode_wide().chain([0]).collect();
    let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 0, wide.as_ptr()) };
    let error_code = unsafe { GetLastError() };
    if handle == 0 {
        return Err(format!("Could not create the per-data-directory mutex (Win32 {error_code})."));
    }
    let guard = SingleInstanceGuard { handle };
    if error_code == ERROR_ALREADY_EXISTS {
        drop(guard);
        return Ok(None);
    }
    Ok(Some(guard))
}

#[cfg(windows)]
fn activate_existing_window() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class_name: *const u16, window_name: *const u16) -> isize;
        fn ShowWindow(hwnd: isize, command: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
    }
    let title: Vec<u16> = "CliDeck".encode_utf16().chain([0]).collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if hwnd != 0 {
            ShowWindow(hwnd, 9);
            SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(not(windows))]
fn acquire_single_instance(_data_dir: Option<&std::path::Path>) -> Result<Option<SingleInstanceGuard>, String> {
    Ok(Some(SingleInstanceGuard {}))
}

#[cfg(windows)]
fn attach_parent_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" { fn AttachConsole(process_id: u32) -> i32; }
    unsafe { AttachConsole(u32::MAX); }
}

#[cfg(not(windows))]
fn attach_parent_console() {}

#[cfg(all(windows, not(debug_assertions)))]
fn show_startup_error(title: &str, message: &str) {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "user32")]
    unsafe extern "system" { fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, kind: u32) -> i32; }
    let text: Vec<u16> = std::ffi::OsStr::new(message).encode_wide().chain([0]).collect();
    let caption: Vec<u16> = std::ffi::OsStr::new(title).encode_wide().chain([0]).collect();
    unsafe { MessageBoxW(0, text.as_ptr(), caption.as_ptr(), 0x10); }
}

#[cfg(any(not(windows), debug_assertions))]
fn show_startup_error(_title: &str, _message: &str) {}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: isize) -> i32;
}

#[cfg(all(test, windows))]
mod single_instance_tests {
    use super::*;

    #[test]
    fn mutex_guard_releases_handle_on_drop_and_blocks_duplicates() {
        let directory = tempfile::tempdir().unwrap();
        let name = single_instance_mutex_name(directory.path()).unwrap();
        let first = create_single_instance_guard(&name).unwrap().unwrap();
        assert!(create_single_instance_guard(&name).unwrap().is_none());
        drop(first);
        assert!(create_single_instance_guard(&name).unwrap().is_some());
    }

    #[test]
    fn data_directory_aliases_share_mutex_but_other_directories_do_not() {
        let directory = tempfile::tempdir().unwrap();
        let name = single_instance_mutex_name(directory.path()).unwrap();
        assert_eq!(name, single_instance_mutex_name(&directory.path().join(".")).unwrap());
        assert_ne!(name, single_instance_mutex_name(&directory.path().join("other")).unwrap());
    }
}
