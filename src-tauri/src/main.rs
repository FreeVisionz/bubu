mod audio;
mod backend;
mod commands;
mod config;
mod diagnostics;
mod hotkeys;
mod state;
mod webkit;

use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, WindowEvent};

use state::AppState;

/// Set once the app state exists; read by the signal thread so SIGTERM/SIGINT
/// still unload PulseAudio modules and stop background threads.
static APP_STATE: OnceLock<Arc<AppState>> = OnceLock::new();

fn main() {
    webkit::configure();
    install_signal_handlers();

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // Returning Err from setup makes Tauri panic in build(); report the
            // startup error and exit cleanly instead (e.g. unsafe library path).
            let state = match AppState::new(app.handle().clone()) {
                Ok(state) => state,
                Err(e) => {
                    eprintln!("bubu: startup failed: {e}");
                    std::process::exit(1);
                }
            };
            app.manage(state.clone());
            let _ = APP_STATE.set(state.clone());
            state.start();

            // System tray is optional: if the desktop has no StatusNotifier host,
            // the app still works and closing the window exits normally.
            if let Err(e) = setup_tray(app, state.clone()) {
                eprintln!("bubu: system tray unavailable: {e}");
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.app_handle().state::<Arc<AppState>>();
                let minimize = state.settings.read().unwrap().minimize_to_tray;
                if minimize && state.tray_available.load(Ordering::Relaxed) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::play_sound,
            commands::stop_sound,
            commands::stop_all,
            commands::set_volumes,
            commands::update_settings,
            commands::bind_sound_key,
            commands::bind_stop_key,
            commands::import_files,
            commands::remove_sound,
            commands::list_apps,
            commands::attach_app,
            commands::import_folder,
            commands::refresh_library,
            commands::clear_library,
            commands::export_debug,
            commands::restart_app,
        ]);
    // Do not panic/abort on a startup failure (e.g. duplicate instance or
    // display init error): print the Tauri error and exit with status 1.
    let app = match builder.build(tauri::generate_context!()) {
        Ok(app) => app,
        Err(e) => {
            eprintln!("bubu: failed to start: {e}");
            std::process::exit(1);
        }
    };
    app.run(|app_handle, event| {
        if let tauri::RunEvent::Exit = event {
            if let Some(state) = app_handle.try_state::<Arc<AppState>>() {
                state.shutdown();
            }
        }
    });
}

/// Graceful shutdown on SIGTERM/SIGINT (service stop, logout): block the signals
/// in the main thread before any Tauri threads exist and consume them in a
/// dedicated `sigwait` thread that shuts the audio backend down cleanly.
#[cfg(unix)]
fn install_signal_handlers() {
    // SAFETY: standard POSIX signal-mask + sigwait pattern; `set` is used only
    // by this thread afterwards.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        let _ = std::thread::Builder::new()
            .name("bubu-signals".into())
            .spawn(move || loop {
                let mut sig: libc::c_int = 0;
                if libc::sigwait(&set, &mut sig) == 0
                    && (sig == libc::SIGTERM || sig == libc::SIGINT)
                {
                    if let Some(state) = APP_STATE.get() {
                        state.shutdown();
                    }
                    std::process::exit(0);
                }
            });
    }
}

#[cfg(not(unix))]
fn install_signal_handlers() {}

fn setup_tray(app: &tauri::App, state: Arc<AppState>) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show bubu", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit bubu", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;

    let mut builder = TrayIconBuilder::with_id("bubu-tray")
        .tooltip("bubu")
        .menu(&menu)
        .show_menu_on_left_click(false);
    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    builder
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "show" => {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
            "quit" => {
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle();
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
        })
        .build(app)?;

    state.tray_available.store(true, Ordering::SeqCst);
    Ok(())
}
