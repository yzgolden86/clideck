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

use gpui::{AppContext, Application, TitlebarOptions, WindowBounds, WindowOptions, px, size};

use cli::LaunchOptions;
use ui::AppView;

fn main() -> ExitCode {
    let options = match LaunchOptions::parse(std::env::args_os().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}\nUsage: clideck [--data-dir <PATH>] [--smoke-test-ms <N>]");
            return ExitCode::from(2);
        }
    };

    let state = match state::AppState::load(options.data_dir.as_deref()) {
        Ok(state) => state,
        Err(error) => {
            eprintln!("failed to load workspace: {error}");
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
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    if smoke_test_ms.is_some() && !smoke_result.get() {
        eprintln!("smoke test ended before the rendered window completed its exit timer");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
