mod downloads;
mod engine_start;
mod menu;
mod mxr_cli;
mod native;
mod navigation;
mod page;
mod settings;
mod shortcut;
mod updates;
mod window_lifecycle;
mod zoom;

use engine_start::{
    after_start, runs_on_this_mac, AfterStart, StartAnswer, StartRequests, ON_ANOTHER_COMPUTER,
    UNSAVED_TEXT,
};
use menu::Command;
use mxr_cli::LaunchError;
use navigation::{
    browser_session_script, classify, may_open_externally, new_message_script, Nav, DOWN_PAGE,
};
use page::{Banner, BannerAction, PageChannel, PageCommand, OVERLAY_PROBE, UNSAVED_PROBE};
use settings::Settings;
use shortcut::ShortcutState;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{
    webview::{DownloadEvent, PageLoadEvent},
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState as KeyState};
use tauri_plugin_updater::UpdaterExt;
use updates::UpdateCheck;
use window_lifecycle::{
    restorable_bridge_url, restore_navigation_target, WindowLifecycle, HIDDEN_UNLOAD_DELAY,
};
use zoom::Zoom;

const MAIN: &str = "main";
const DESK: tauri::window::Color = tauri::window::Color(0x0d, 0x16, 0x1f, 0xff);
const SHORTCUT_ENV: &str = "MXR_DESKTOP_SHORTCUT";
const BADGE_INTERVAL: Duration = Duration::from_secs(60);
const SAVE_WAIT: Duration = Duration::from_secs(15);
const _RECOMPILE_WHEN_RELEASE_CONFIG_CHANGES: Option<&str> = option_env!("TAURI_CONFIG");
const _RECOMPILE_WHEN_TAURI_CONFIG_FILE_CHANGES: &str = include_str!("../tauri.conf.json");

#[derive(Default)]
struct UpdateCheckState {
    in_flight: bool,
    manual_requested: bool,
}

#[derive(Default)]
struct Shell {
    bridge: Mutex<Option<Url>>,
    last_bridge_url: Mutex<Option<Url>>,
    bridge_loaded: AtomicBool,
    browser_code: Mutex<Option<String>>,
    launching: AtomicBool,
    start_requests: StartRequests,
    warned_of_unsaved_text: AtomicBool,
    lifecycle: WindowLifecycle,
    pending_new_message: AtomicBool,
    pending_menu_command: Mutex<Option<&'static Command>>,
    update_check: Mutex<UpdateCheckState>,
    update_ready: Mutex<Option<String>>,
    restarting: AtomicBool,
    full_screen: AtomicBool,
    page: PageChannel,
    banner: Mutex<Option<Banner>>,
    shortcut: Mutex<Option<(Shortcut, bool)>>,
    badge_refresh: Mutex<Option<Sender<()>>>,
    downloads: Mutex<HashMap<Url, String>>,
}

impl Shell {
    fn bridge(&self) -> Option<Url> {
        self.bridge.lock().ok().and_then(|bridge| bridge.clone())
    }

    fn set_bridge(&self, url: Url) {
        if let Ok(mut bridge) = self.bridge.lock() {
            *bridge = Some(url);
        }
    }

    fn last_bridge_url(&self) -> Option<Url> {
        self.last_bridge_url.lock().ok().and_then(|url| url.clone())
    }

    fn record_bridge_url(&self, url: Url) {
        if let Ok(mut slot) = self.last_bridge_url.lock() {
            *slot = Some(url);
        }
    }

    fn set_pending_menu_command(&self, command: &'static Command) {
        if let Ok(mut slot) = self.pending_menu_command.lock() {
            *slot = Some(command);
        }
    }

    fn take_pending_menu_command(&self) -> Option<&'static Command> {
        self.pending_menu_command
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
    }

    fn banner(&self) -> Option<Banner> {
        self.banner.lock().ok().and_then(|banner| banner.clone())
    }

    fn set_banner(&self, banner: Option<Banner>) {
        if let Ok(mut slot) = self.banner.lock() {
            *slot = banner;
        }
    }

    fn update_ready(&self) -> Option<String> {
        self.update_ready
            .lock()
            .ok()
            .and_then(|ready| ready.clone())
    }

    fn refresh_badge(&self) {
        if let Ok(slot) = self.badge_refresh.lock() {
            if let Some(refresh) = slot.as_ref() {
                let _ = refresh.send(());
            }
        }
    }
}

fn settings_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join(settings::FILE_NAME))
}

fn change_settings(app: &AppHandle, change: impl FnOnce(&mut Settings)) -> std::io::Result<()> {
    let path = settings_path(app).ok_or(std::io::ErrorKind::NotFound)?;
    let mut settings = Settings::load(&path);
    change(&mut settings);
    settings.save(&path)
}

fn environment_shortcut() -> Option<String> {
    std::env::var(SHORTCUT_ENV).ok()
}

fn shortcut_state(app: &AppHandle, error: Option<String>) -> Option<ShortcutState> {
    let shell = app.state::<Arc<Shell>>();
    let current = shell.shortcut.lock().ok().and_then(|current| *current);
    current.map(|(shortcut, active)| shortcut::state(&shortcut, active, error))
}

fn change_shortcut(app: &AppHandle, keys: Option<&str>) -> Option<ShortcutState> {
    let shell = app.state::<Arc<Shell>>();
    let next = match keys {
        Some(keys) => match shortcut::parse_choice(keys) {
            Ok(next) => next,
            Err(error) => return shortcut_state(app, Some(error)),
        },
        None => shortcut::chosen(None, environment_shortcut().as_deref()),
    };
    let current = shell.shortcut.lock().ok().and_then(|current| *current);
    if current != Some((next, true)) {
        if app.global_shortcut().register(next).is_err() {
            let error = format!(
                "{} is taken by another app. Try a different one.",
                shortcut::label(&next)
            );
            return shortcut_state(app, Some(error));
        }
        if let Some((previous, true)) = current {
            let _ = app.global_shortcut().unregister(previous);
        }
        if let Ok(mut slot) = shell.shortcut.lock() {
            *slot = Some((next, true));
        }
    }
    let saved = change_settings(app, |settings| {
        settings.shortcut = keys.map(|_| next.into_string());
    });
    shortcut_state(
        app,
        saved
            .err()
            .map(|_| "This works until you quit mxr. mxr couldn't save it.".to_string()),
    )
}

fn show_main(app: &AppHandle) -> Option<WebviewWindow> {
    let shell = app.state::<Arc<Shell>>();
    shell.lifecycle.mark_shown();
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        return Some(window);
    }
    create_main_window(app).ok()?;
    let window = app.get_webview_window(MAIN)?;
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
    start_web(app);
    Some(window)
}

fn schedule_hidden_unload(app: &AppHandle) {
    let shell = Arc::clone(&app.state::<Arc<Shell>>());
    let (_, should_spawn) = shell.lifecycle.mark_hidden(HIDDEN_UNLOAD_DELAY);
    if !should_spawn {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || loop {
        let generation = shell.lifecycle.wait_for_next_due();
        let unload_app = app.clone();
        let _ = app.run_on_main_thread(move || {
            unload_hidden_main(&unload_app, generation);
        });
    });
}

fn unload_hidden_main(app: &AppHandle, generation: u64) {
    let shell = app.state::<Arc<Shell>>();
    if shell.launching.load(Ordering::SeqCst) {
        return;
    }
    if !shell.lifecycle.try_begin_unload(generation) {
        return;
    }
    let Some(window) = app.get_webview_window(MAIN) else {
        return;
    };
    if let Ok(current) = window.url() {
        if let Some(saved) = restorable_bridge_url(&current, shell.bridge().as_ref()) {
            shell.record_bridge_url(saved);
        }
    }
    shell.bridge_loaded.store(false, Ordering::SeqCst);
    if window.destroy().is_err() {
        shell.lifecycle.cancel_failed_unload(generation);
    }
}

fn open_new_message(app: &AppHandle) {
    let shell = app.state::<Arc<Shell>>();
    let was_loaded = shell.bridge_loaded.load(Ordering::SeqCst);
    let Some(window) = show_main(app) else { return };
    if was_loaded && shell.bridge_loaded.load(Ordering::SeqCst) {
        if let Some(script) = shell
            .bridge()
            .and_then(|bridge| new_message_script(&bridge))
        {
            let _ = window.eval(script);
            return;
        }
    }
    shell.pending_new_message.store(true, Ordering::SeqCst);
}

fn run_menu_command(app: &AppHandle, command: &'static Command) {
    let shell = app.state::<Arc<Shell>>();
    let was_loaded = shell.bridge_loaded.load(Ordering::SeqCst);
    let Some(window) = show_main(app) else { return };
    if was_loaded && shell.bridge_loaded.load(Ordering::SeqCst) {
        if let Some(script) = shell
            .bridge()
            .and_then(|bridge| menu::menu_action_script(&bridge, &command.ids))
        {
            let _ = window.eval(script);
            return;
        }
    }
    shell.set_pending_menu_command(command);
}

fn show_banner(app: &AppHandle, banner: Banner) {
    let shell = app.state::<Arc<Shell>>();
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.eval(shell.page.banner_script(&banner));
    }
    shell.set_banner(Some(banner));
}

fn ready_banner(version: &str) -> Banner {
    Banner::restart(format!("mxr {version} is installed. Restart to use it."))
}

fn has_unsaved_work(app: &AppHandle) -> Option<bool> {
    let shell = app.state::<Arc<Shell>>();
    if !shell.bridge_loaded.load(Ordering::SeqCst) {
        return Some(false);
    }
    let Some(window) = app.get_webview_window(MAIN) else {
        return Some(false);
    };
    let (tx, rx) = mpsc::channel();
    window
        .eval_with_callback(UNSAVED_PROBE, move |answer| {
            let _ = tx.send(answer);
        })
        .ok()?;
    match rx.recv_timeout(Duration::from_secs(2)).ok()?.as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn restart_when_saved(app: &AppHandle) {
    let shell = app.state::<Arc<Shell>>();
    if shell.restarting.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let shell = app.state::<Arc<Shell>>();
        let deadline = Instant::now() + SAVE_WAIT;
        let mut told = false;
        while Instant::now() < deadline {
            match has_unsaved_work(&app) {
                Some(false) => {
                    app.request_restart();
                    return;
                }
                Some(true) if !told => {
                    told = true;
                    show_banner(&app, Banner::note("Saving your draft before the restart…"));
                }
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        shell.restarting.store(false, Ordering::SeqCst);
        show_banner(
            &app,
            Banner::restart(
                "mxr did not restart, because your last edits are not saved yet. Try again in a moment.",
            ),
        );
    });
}

fn watch_badge(app: &AppHandle) {
    let (tx, rx) = mpsc::channel();
    if let Ok(mut slot) = app.state::<Arc<Shell>>().badge_refresh.lock() {
        *slot = Some(tx);
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let mut misses = 0;
        loop {
            match rx.recv_timeout(BADGE_INTERVAL) {
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
                Ok(()) => {
                    std::thread::sleep(Duration::from_millis(300));
                    while rx.try_recv().is_ok() {}
                }
            }
            if app.state::<Arc<Shell>>().bridge().is_none() {
                continue;
            }
            let count = match mxr_cli::waiting_count() {
                Some(count) => {
                    misses = 0;
                    count
                }
                None => {
                    misses += 1;
                    if misses < 2 {
                        continue;
                    }
                    0
                }
            };
            let _ = app.run_on_main_thread(move || native::set_dock_badge(count));
        }
    });
}

fn show_menu_keys(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(rows) = mxr_cli::web_keys() {
            let keys = menu::shown_keys(Some(&rows));
            let _ = app.run_on_main_thread(move || native::show_menu_keys(&keys));
        }
    });
}

fn run_page_command(app: &AppHandle, command: PageCommand) {
    let shell = app.state::<Arc<Shell>>();
    let Some(window) = app.get_webview_window(MAIN) else {
        return;
    };
    let reply = |request: &str, state: Option<ShortcutState>| {
        let _ = window.eval(shell.page.reply_script(request, &state));
    };
    match command {
        PageCommand::Drag => {
            let _ = window.start_dragging();
        }
        PageCommand::TitleBarDoubleClick => native::title_bar_double_click(&window),
        PageCommand::BannerAction => match shell.banner().and_then(|banner| banner.action) {
            Some((_, BannerAction::Restart)) if shell.update_ready().is_some() => {
                restart_when_saved(app);
            }
            Some((_, BannerAction::Open(url))) => open_externally(&url),
            _ => {}
        },
        PageCommand::BannerClosed => shell.set_banner(None),
        PageCommand::RefreshBadge => shell.refresh_badge(),
        PageCommand::GetShortcut { request } => reply(&request, shortcut_state(app, None)),
        PageCommand::SetShortcut { request, keys } => {
            reply(&request, change_shortcut(app, keys.as_deref()));
        }
        PageCommand::StartEngine { request } => start_engine(app, request),
    }
}

fn show_zoom(app: &AppHandle, window: &WebviewWindow) {
    let scale = zoom::scale(saved_zoom(app));
    let _ = window.set_zoom(scale);
    let _ = window.eval(app.state::<Arc<Shell>>().page.zoom_script(scale));
}

fn saved_zoom(app: &AppHandle) -> u16 {
    settings_path(app)
        .and_then(|path| Settings::load(&path).zoom)
        .unwrap_or(zoom::ACTUAL)
}

fn change_zoom(app: &AppHandle, change: Zoom) {
    let percent = change.from(saved_zoom(app));
    if change_settings(app, |settings| settings.zoom = Some(percent)).is_err() {
        show_banner(app, Banner::note("Could not save the new size."));
    } else if let Some(window) = app.get_webview_window(MAIN) {
        show_zoom(app, &window);
    }
}

#[cfg(target_os = "macos")]
fn fit_title_bar(window: &WebviewWindow) {
    let target = window.clone();
    let _ = window.eval_with_callback(OVERLAY_PROBE, move |fits| {
        let style = if fits == "true" {
            tauri::TitleBarStyle::Overlay
        } else {
            let shell = target.state::<Arc<Shell>>();
            let _ = target.eval(shell.page.no_overlay_script());
            tauri::TitleBarStyle::Visible
        };
        let _ = target.set_title_bar_style(style);
        native::focus_page(&target);
    });
}

#[cfg(not(target_os = "macos"))]
fn fit_title_bar(_window: &WebviewWindow) {}

fn check_for_updates(app: &AppHandle, user_initiated: bool) {
    let current = app.package_info().version.to_string();
    if !user_initiated && updates::is_dev_version(&current) {
        return;
    }
    let shell = app.state::<Arc<Shell>>();
    if let Some(version) = shell.update_ready() {
        if user_initiated {
            let _ = show_main(app);
            show_banner(app, ready_banner(&version));
        }
        return;
    }
    if user_initiated {
        let _ = show_main(app);
        show_banner(app, Banner::note("Checking for updates…"));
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
    tauri::async_runtime::spawn(async move {
        let updater_result = match app
            .updater_builder()
            .timeout(std::time::Duration::from_secs(300))
            .build()
        {
            Ok(updater) => updater.check().await.map_err(|err| err.to_string()),
            Err(err) => Err(err.to_string()),
        };
        let shell = app.state::<Arc<Shell>>();
        let manual_feedback = match shell.update_check.lock() {
            Ok(state) => user_initiated || state.manual_requested,
            Err(_) => user_initiated,
        };
        match updater_result {
            Ok(Some(update)) => {
                let next_version = update.version.clone();
                if manual_feedback {
                    let message = format!("Downloading and installing mxr {next_version}…");
                    show_banner(&app, Banner::note(message));
                }
                match update.download_and_install(|_, _| {}, || {}).await {
                    Ok(()) => {
                        if let Ok(mut ready) = shell.update_ready.lock() {
                            *ready = Some(next_version.clone());
                        }
                        finish_update_check(&app, user_initiated);
                        let _ = change_settings(&app, |settings| {
                            settings.installed_update = Some(next_version.clone());
                        });
                        show_banner(&app, ready_banner(&next_version));
                    }
                    Err(_) => {
                        if finish_update_check(&app, user_initiated) {
                            let message =
                                format!("mxr {next_version} could not install automatically.");
                            show_banner(
                                &app,
                                link_banner(
                                    message,
                                    "Download update",
                                    updates::stable_dmg_download_url(),
                                ),
                            );
                        }
                    }
                }
            }
            Ok(None) => {
                if finish_update_check(&app, user_initiated) {
                    let message = format!("You have the latest version of mxr ({current}).");
                    show_banner(&app, Banner::brief(message));
                }
            }
            Err(_) => {
                let current_for_fallback = current.clone();
                let fallback = tauri::async_runtime::spawn_blocking(move || {
                    updates::check_latest_release(&current_for_fallback)
                })
                .await
                .unwrap_or(UpdateCheck::Unavailable);
                let show_feedback = finish_update_check(&app, user_initiated);
                match fallback {
                    UpdateCheck::Available(info) => {
                        let message = format!("mxr {} is available.", info.latest_version);
                        show_banner(
                            &app,
                            link_banner(message, "Download update", &info.download_url),
                        );
                    }
                    UpdateCheck::UpToDate(version) if show_feedback => {
                        let message = format!("You have the latest version of mxr ({version}).");
                        show_banner(&app, Banner::brief(message));
                    }
                    UpdateCheck::Unavailable if show_feedback => {
                        show_banner(
                            &app,
                            link_banner(
                                "Could not check for updates right now.",
                                "Open releases",
                                updates::RELEASES_PAGE_URL,
                            ),
                        );
                    }
                    _ => {}
                }
            }
        }
    });
}

fn link_banner(message: impl Into<String>, label: &str, url: &str) -> Banner {
    let message = message.into();
    match Url::parse(url) {
        Ok(url) => Banner::open(message, label, url),
        Err(_) => Banner::note(message),
    }
}

fn finish_update_check(app: &AppHandle, user_initiated: bool) -> bool {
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
    show_feedback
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
                let saved = shell.last_bridge_url();
                let navigate = restore_navigation_target(
                    &target.url,
                    target.browser_code.is_some(),
                    saved.as_ref(),
                );
                if let Ok(mut bridge) = shell.bridge.lock() {
                    *bridge = Some(target.url.clone());
                }
                if let Ok(mut code) = shell.browser_code.lock() {
                    *code = target.browser_code;
                }
                shell.refresh_badge();
                show_menu_keys(&app);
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

fn start_engine(app: &AppHandle, request: String) {
    let shell = app.state::<Arc<Shell>>();
    if !shell.start_requests.join(request) {
        return;
    }
    if shell.launching.swap(true, Ordering::SeqCst) {
        answer_start(app, Some(LaunchError::TimedOut.reason()));
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let problem = start_engine_for_open_page(&app);
        app.state::<Arc<Shell>>()
            .launching
            .store(false, Ordering::SeqCst);
        answer_start(&app, problem);
    });
}

fn answer_start(app: &AppHandle, problem: Option<&'static str>) {
    let shell = app.state::<Arc<Shell>>();
    let requests = shell.start_requests.finish();
    if let Some(window) = app.get_webview_window(MAIN) {
        for request in requests {
            let _ = window.eval(shell.page.reply_script(&request, &StartAnswer { problem }));
        }
    }
}

fn start_engine_for_open_page(app: &AppHandle) -> Option<&'static str> {
    let failed = Some(LaunchError::Failed.reason());
    let shell = app.state::<Arc<Shell>>();
    let Some(bridge) = shell.bridge() else {
        return failed;
    };
    if !runs_on_this_mac(&bridge) {
        return Some(ON_ANOTHER_COMPUTER);
    }
    let warned = shell.warned_of_unsaved_text.swap(false, Ordering::SeqCst);
    let launched = mxr_cli::launch(mxr_cli::LAUNCH_TIMEOUT);
    let Some(window) = app.get_webview_window(MAIN) else {
        return failed;
    };
    match after_start(launched, &bridge, window.url().ok().as_ref()) {
        AfterStart::Refuse(problem) => Some(problem),
        AfterStart::Stay => {
            shell.refresh_badge();
            None
        }
        AfterStart::GoTo { bridge: new, page } => {
            if !warned && has_unsaved_work(app) != Some(false) {
                shell.warned_of_unsaved_text.store(true, Ordering::SeqCst);
                return Some(UNSAVED_TEXT);
            }
            shell.set_bridge(new);
            shell.bridge_loaded.store(false, Ordering::SeqCst);
            if window.navigate(page).is_err() {
                shell.set_bridge(bridge);
                shell.bridge_loaded.store(true, Ordering::SeqCst);
                return failed;
            }
            shell.refresh_badge();
            None
        }
    }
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
    let shell = app.state::<Arc<Shell>>();
    let page_script = shell
        .page
        .initialization_script(&app.package_info().version.to_string());
    let builder = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("down.html".into()))
        .initialization_script(page_script);
    #[cfg(target_os = "macos")]
    let builder = builder
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(tauri::LogicalPosition::new(16.0, 26.0));
    builder
        .title("mxr")
        .inner_size(1280.0, 840.0)
        .min_inner_size(900.0, 600.0)
        .background_color(DESK)
        .on_navigation(move |url| {
            let shell = nav_app.state::<Arc<Shell>>();
            if let Some(command) = shell.page.parse(url) {
                run_page_command(&nav_app, command);
                return false;
            }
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
            let full_screen = shell.full_screen.load(Ordering::SeqCst);
            let _ = window.eval(shell.page.full_screen_script(full_screen));
            show_zoom(&load_app, &window);
            if let Some(banner) = shell.banner() {
                let _ = window.eval(shell.page.banner_script(&banner));
            }
            let Some(target) = shell.bridge() else {
                return;
            };
            if payload.url().origin() != target.origin() {
                return;
            }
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
            shell.bridge_loaded.store(true, Ordering::SeqCst);
            shell.warned_of_unsaved_text.store(false, Ordering::SeqCst);
            fit_title_bar(&window);
            if let Some(saved) = restorable_bridge_url(payload.url(), Some(&target)) {
                shell.record_bridge_url(saved);
            }
            if shell.pending_new_message.swap(false, Ordering::SeqCst) {
                if let Some(script) = new_message_script(&target) {
                    let _ = window.eval(script);
                }
            }
            if let Some(command) = shell.take_pending_menu_command() {
                if let Some(script) = menu::menu_action_script(&target, &command.ids) {
                    let _ = window.eval(script);
                }
            }
        })
        .on_new_window(move |url, _features| {
            open_externally(&url);
            tauri::webview::NewWindowResponse::Deny
        })
        .on_download(move |webview, event| {
            let shell = dl_app.state::<Arc<Shell>>();
            let say = |name: &str, outcome| {
                let on_bridge = webview
                    .url()
                    .is_ok_and(|page| downloads::is_from_bridge(&page, shell.bridge().as_ref()));
                if on_bridge {
                    let _ = webview.eval(downloads::outcome_script(name, outcome));
                }
            };
            match event {
                DownloadEvent::Requested { url, destination } => {
                    if !downloads::is_from_bridge(&url, shell.bridge().as_ref()) {
                        return false;
                    }
                    let folder = dl_app
                        .path()
                        .download_dir()
                        .ok()
                        .filter(|dir| std::fs::create_dir_all(dir).is_ok());
                    let Some(dir) = folder else {
                        say(
                            &downloads::file_name(Some(destination)),
                            downloads::Outcome::NoFolder,
                        );
                        return false;
                    };
                    *destination =
                        downloads::destination(&dir, destination.file_name(), |p| p.exists());
                    if let Ok(mut names) = shell.downloads.lock() {
                        names.insert(url, downloads::file_name(Some(destination)));
                    }
                    true
                }
                DownloadEvent::Finished { url, path, success } => {
                    if downloads::is_from_bridge(&url, shell.bridge().as_ref()) {
                        let asked = shell
                            .downloads
                            .lock()
                            .ok()
                            .and_then(|mut names| names.remove(&url));
                        say(
                            &asked.unwrap_or_else(|| downloads::file_name(path.as_deref())),
                            if success {
                                downloads::Outcome::Saved
                            } else {
                                downloads::Outcome::Failed
                            },
                        );
                    }
                    true
                }
                _ => true,
            }
        })
        .build()?;
    Ok(())
}

pub fn run() {
    let context: tauri::Context = tauri::generate_context!();
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("{}", context.package_info().version);
        return;
    }
    let app = tauri::Builder::default()
        // Must be registered first.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }))
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _, event| {
                    if event.state() == KeyState::Pressed {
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
            } else if id == menu::DOCUMENTATION_ID {
                if let Ok(url) = Url::parse(menu::DOCUMENTATION_URL) {
                    open_externally(&url);
                }
            } else if id == menu::NEW_MESSAGE_ID {
                open_new_message(app);
            } else if let Some(change) = menu::zoom(id) {
                change_zoom(app, change);
            } else if let Some(command) = menu::find(id) {
                run_menu_command(app, command);
            }
        })
        .manage(Arc::new(Shell::default()))
        .setup(|app| {
            let settings = settings_path(app.handle())
                .map(|path| Settings::load(&path))
                .unwrap_or_default();
            let shell = app.state::<Arc<Shell>>();
            if let Some(version) = settings.installed_update {
                let _ = change_settings(app.handle(), |settings| settings.installed_update = None);
                if version == app.package_info().version.to_string() {
                    shell.set_banner(Some(Banner::brief(format!(
                        "mxr is now version {version}."
                    ))));
                }
            }
            create_main_window(app.handle())?;
            let shortcut = shortcut::chosen(
                settings.shortcut.as_deref(),
                environment_shortcut().as_deref(),
            );
            let active = app.global_shortcut().register(shortcut).is_ok();
            if let Ok(mut slot) = shell.shortcut.lock() {
                *slot = Some((shortcut, active));
            }
            watch_badge(app.handle());
            start_web(app.handle());
            check_for_updates(app.handle(), false);
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != MAIN {
                return;
            }
            let shell = window.state::<Arc<Shell>>();
            match event {
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let _ = window.hide();
                    schedule_hidden_unload(window.app_handle());
                }
                WindowEvent::Focused(_) => shell.refresh_badge(),
                WindowEvent::Resized(_) => {
                    let on = window.is_fullscreen().unwrap_or(false);
                    if shell.full_screen.swap(on, Ordering::SeqCst) != on {
                        if let Some(webview) = window.get_webview_window(MAIN) {
                            let _ = webview.eval(shell.page.full_screen_script(on));
                            native::focus_page(&webview);
                        }
                    }
                }
                _ => {}
            }
        })
        .build(context)
        .expect("failed to build the mxr desktop app");

    app.run(|app, event| match event {
        RunEvent::Ready => {
            native::set_zoom_in_keys();
            native::show_menu_keys(&menu::shown_keys(None));
        }
        RunEvent::Reopen { .. } => {
            show_main(app);
        }
        RunEvent::ExitRequested {
            api, code: None, ..
        } if app
            .state::<Arc<Shell>>()
            .lifecycle
            .is_unloaded_while_hidden() =>
        {
            api.prevent_exit();
        }
        _ => {}
    });
}
