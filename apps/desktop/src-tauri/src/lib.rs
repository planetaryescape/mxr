mod downloads;
mod menu;
mod mxr_cli;
mod navigation;
mod updates;

use mxr_cli::LaunchError;
use navigation::{
    browser_session_script, classify, may_open_externally, new_message_script, Nav, DOWN_PAGE,
};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{
    webview::{DownloadEvent, PageLoadEvent},
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use updates::{UpdateCheck, UpdateInfo};

const MAIN: &str = "main";
const DESK: tauri::window::Color = tauri::window::Color(0x0d, 0x16, 0x1f, 0xff);
const SHORTCUT_ENV: &str = "MXR_DESKTOP_SHORTCUT";

#[derive(Default)]
struct UpdateCheckState {
    in_flight: bool,
    manual_requested: bool,
}

#[derive(Default)]
struct Shell {
    bridge: Mutex<Option<Url>>,
    bridge_loaded: AtomicBool,
    browser_code: Mutex<Option<String>>,
    launching: AtomicBool,
    update_check: Mutex<UpdateCheckState>,
    pending_update: Mutex<Option<UpdateInfo>>,
}

impl Shell {
    fn bridge(&self) -> Option<Url> {
        self.bridge.lock().ok().and_then(|bridge| bridge.clone())
    }

    fn allowed_origin(&self) -> String {
        self.bridge()
            .map(|url| url.origin().ascii_serialization())
            .unwrap_or_else(|| "tauri://localhost".to_string())
    }
}

fn default_shortcut() -> Shortcut {
    Shortcut::new(
        Some(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SUPER),
        Code::KeyM,
    )
}

fn configured_shortcut() -> Shortcut {
    std::env::var(SHORTCUT_ENV)
        .ok()
        .and_then(|value| Shortcut::from_str(value.trim()).ok())
        .unwrap_or_else(default_shortcut)
}

fn show_main(app: &AppHandle) -> Option<WebviewWindow> {
    let window = app.get_webview_window(MAIN)?;
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
    Some(window)
}

fn open_new_message(app: &AppHandle) {
    let Some(window) = show_main(app) else { return };
    let shell = app.state::<Arc<Shell>>();
    if let Some(script) = shell
        .bridge()
        .and_then(|bridge| new_message_script(&bridge))
    {
        let _ = window.eval(script);
    }
}

fn run_menu_command(app: &AppHandle, id: &str) {
    let Some(window) = show_main(app) else { return };
    let shell = app.state::<Arc<Shell>>();
    if let Some(script) = shell
        .bridge()
        .and_then(|bridge| menu::menu_action_script(&bridge, id))
    {
        let _ = window.eval(script);
    }
}

fn show_update_banner(
    app: &AppHandle,
    message: &str,
    action_label: Option<&str>,
    action_url: Option<&str>,
    auto_dismiss_ms: Option<u64>,
) {
    let Some(window) = app.get_webview_window(MAIN) else {
        return;
    };
    let shell = app.state::<Arc<Shell>>();
    let origin = shell.allowed_origin();
    if let Some(script) =
        updates::banner_script(&origin, message, action_label, action_url, auto_dismiss_ms)
    {
        let _ = window.eval(script);
    }
}

fn check_for_updates(app: &AppHandle, user_initiated: bool) {
    let current = app.package_info().version.to_string();
    if !user_initiated && updates::is_dev_version(&current) {
        return;
    }
    let shell = app.state::<Arc<Shell>>();
    if user_initiated {
        let _ = show_main(app);
        show_update_banner(app, "Checking for updates…", None, None, None);
    }
    let should_spawn = {
        let Ok(mut state) = shell.update_check.lock() else {
            return;
        };
        if user_initiated {
            state.manual_requested = true;
        }
        if state.in_flight {
            false
        } else {
            state.in_flight = true;
            true
        }
    };
    if !should_spawn {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let result = updates::check_latest_release(&current);
        let shell = app.state::<Arc<Shell>>();
        let show_feedback = match shell.update_check.lock() {
            Ok(mut state) => {
                let manual = state.manual_requested;
                state.manual_requested = false;
                state.in_flight = false;
                user_initiated || manual
            }
            Err(_) => user_initiated,
        };
        match result {
            UpdateCheck::Available(info) => {
                let message = format!("mxr {} is available.", info.latest_version);
                if !shell.bridge_loaded.load(Ordering::SeqCst) {
                    if let Ok(mut pending) = shell.pending_update.lock() {
                        *pending = Some(info.clone());
                    }
                }
                show_update_banner(
                    &app,
                    &message,
                    Some("Download update"),
                    Some(&info.download_url),
                    None,
                );
            }
            UpdateCheck::UpToDate(version) if show_feedback => {
                let message = format!("You have the latest version of mxr ({version}).");
                show_update_banner(&app, &message, None, None, Some(5000));
            }
            UpdateCheck::Unavailable if show_feedback => {
                show_update_banner(
                    &app,
                    "Could not check for updates right now.",
                    Some("Open releases"),
                    Some(updates::RELEASES_PAGE_URL),
                    None,
                );
            }
            _ => {}
        }
    });
}

fn down_url(reason: &str) -> Url {
    let mut url = Url::parse(DOWN_PAGE).expect("DOWN_PAGE is a valid URL");
    url.set_query(Some(&format!("reason={reason}")));
    url
}

fn start_web(app: &AppHandle) {
    let shell = app.state::<Arc<Shell>>();
    if shell.launching.swap(true, Ordering::SeqCst) {
        return;
    }
    shell.bridge_loaded.store(false, Ordering::SeqCst);
    if let Ok(mut code) = shell.browser_code.lock() {
        *code = None;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let shell = app.state::<Arc<Shell>>();
        let target = match mxr_cli::launch(mxr_cli::LAUNCH_TIMEOUT) {
            Ok(target) => {
                let mut navigate = target.url.clone();
                if target.browser_code.is_some() {
                    navigate.set_path(navigation::BROWSER_LAUNCH_PATH);
                }
                if let Ok(mut bridge) = shell.bridge.lock() {
                    *bridge = Some(target.url.clone());
                }
                if let Ok(mut code) = shell.browser_code.lock() {
                    *code = target.browser_code;
                }
                navigate
            }
            Err(error) => {
                if let Ok(mut bridge) = shell.bridge.lock() {
                    *bridge = None;
                }
                down_url(LaunchError::reason(error))
            }
        };
        shell.launching.store(false, Ordering::SeqCst);
        if let Some(window) = app.get_webview_window(MAIN) {
            if window.navigate(target).is_err() {
                if let Ok(mut bridge) = shell.bridge.lock() {
                    *bridge = None;
                }
                let _ = window.navigate(down_url(LaunchError::Failed.reason()));
            }
        }
    });
}

fn open_externally(url: &Url) {
    if may_open_externally(url) {
        let _ = tauri_plugin_opener::open_url(url.as_str(), None::<&str>);
    }
}

fn create_main_window(app: &AppHandle) -> tauri::Result<()> {
    let nav_app = app.clone();
    let dl_app = app.clone();
    let load_app = app.clone();
    WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("down.html".into()))
        .title("mxr")
        .inner_size(1280.0, 840.0)
        .min_inner_size(900.0, 600.0)
        .background_color(DESK)
        .on_navigation(move |url| {
            let shell = nav_app.state::<Arc<Shell>>();
            match classify(url, shell.bridge().as_ref()) {
                Nav::Allow => true,
                Nav::Retry => {
                    start_web(&nav_app);
                    false
                }
                Nav::External => {
                    open_externally(url);
                    false
                }
                Nav::Deny => false,
            }
        })
        .on_page_load(move |window, payload| {
            if payload.event() != PageLoadEvent::Finished {
                return;
            }
            let shell = load_app.state::<Arc<Shell>>();
            let Some(target) = shell.bridge() else {
                return;
            };
            if payload.url().origin() != target.origin() {
                return;
            }
            shell.bridge_loaded.store(true, Ordering::SeqCst);
            if let Ok(mut pending) = shell.browser_code.lock() {
                if let Some(code) = pending.as_deref() {
                    if let Some(script) = browser_session_script(payload.url(), &target, code) {
                        *pending = None;
                        drop(pending);
                        if window.eval(script).is_err() {
                            let _ = window.navigate(down_url(LaunchError::Failed.reason()));
                        }
                        return;
                    }
                }
            }
            let pending_update = shell
                .pending_update
                .lock()
                .ok()
                .and_then(|mut slot| slot.take());
            if let Some(info) = pending_update {
                let origin = target.origin().ascii_serialization();
                let message = format!("mxr {} is available.", info.latest_version);
                if let Some(script) = updates::banner_script(
                    &origin,
                    &message,
                    Some("Download update"),
                    Some(&info.download_url),
                    None,
                ) {
                    let _ = window.eval(script);
                }
            }
        })
        .on_new_window(move |url, _features| {
            open_externally(&url);
            tauri::webview::NewWindowResponse::Deny
        })
        .on_download(move |_webview, event| {
            let shell = dl_app.state::<Arc<Shell>>();
            match event {
                DownloadEvent::Requested { url, destination } => {
                    if !downloads::is_from_bridge(&url, shell.bridge().as_ref()) {
                        return false;
                    }
                    let Ok(dir) = dl_app.path().download_dir() else {
                        return false;
                    };
                    *destination =
                        downloads::destination(&dir, destination.file_name(), |p| p.exists());
                    true
                }
                _ => true,
            }
        })
        .build()?;
    Ok(())
}

pub fn run() {
    let shortcut = configured_shortcut();

    let app = tauri::Builder::default()
        // Must be registered first.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }))
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, pressed, event| {
                    if *pressed == shortcut && event.state() == ShortcutState::Pressed {
                        open_new_message(app);
                    }
                })
                .build(),
        )
        .menu(menu::build)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if id == menu::CHECK_FOR_UPDATES_ID {
                check_for_updates(app, true);
            } else if menu::is_command(id) {
                run_menu_command(app, id);
            }
        })
        .manage(Arc::new(Shell::default()))
        .setup(move |app| {
            create_main_window(app.handle())?;
            let _ = app.global_shortcut().register(shortcut);
            start_web(app.handle());
            check_for_updates(app.handle(), false);
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == MAIN {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("failed to build the mxr desktop app");

    app.run(|app, event| {
        if let RunEvent::Reopen { .. } = event {
            show_main(app);
        }
    });
}
