#[cfg(target_os = "macos")]
mod macos {
    use dispatch2::DispatchQueue;
    use objc2::runtime::AnyClass;
    use objc2::{AllocAnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSMenuItemBadge, NSWindow};
    use objc2_foundation::{NSString, NSUserDefaults};
    use tauri::{Webview, WebviewWindow};

    pub fn show_menu_keys(keys: &[(&str, Option<String>)]) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        if AnyClass::get(c"NSMenuItemBadge").is_none() {
            return;
        }
        let Some(menu) = NSApplication::sharedApplication(mtm).mainMenu() else {
            return;
        };
        for submenu in menu.itemArray().iter().filter_map(|item| item.submenu()) {
            for (title, key) in keys {
                if let Some(item) = submenu.itemWithTitle(&NSString::from_str(title)) {
                    let badge = key.as_ref().map(|key| {
                        NSMenuItemBadge::initWithString(
                            NSMenuItemBadge::alloc(),
                            &NSString::from_str(key),
                        )
                    });
                    item.setBadge(badge.as_deref());
                }
            }
        }
    }

    pub fn set_dock_badge(count: u32) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let label = (count > 0).then(|| NSString::from_str(&count.to_string()));
        NSApplication::sharedApplication(mtm)
            .dockTile()
            .setBadgeLabel(label.as_deref());
    }

    pub fn focus_page(window: &WebviewWindow) {
        let page: Webview = window.as_ref().clone();
        DispatchQueue::main().exec_async(move || {
            let _ = page.set_focus();
        });
    }

    pub fn title_bar_double_click(window: &WebviewWindow) {
        let choice = NSUserDefaults::standardUserDefaults()
            .stringForKey(&NSString::from_str("AppleActionOnDoubleClick"))
            .map(|value| value.to_string());
        let Ok(handle) = window.ns_window() else {
            return;
        };
        let Some(window) = (unsafe { handle.cast::<NSWindow>().as_ref() }) else {
            return;
        };
        match choice.as_deref() {
            Some("None") => {}
            Some("Minimize") => window.performMiniaturize(None),
            _ => window.performZoom(None),
        }
    }
}

#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(not(target_os = "macos"))]
mod other {
    use tauri::WebviewWindow;

    pub fn show_menu_keys(_keys: &[(&str, Option<String>)]) {}

    pub fn set_dock_badge(_count: u32) {}

    pub fn focus_page(_window: &WebviewWindow) {}

    pub fn title_bar_double_click(_window: &WebviewWindow) {}
}

#[cfg(not(target_os = "macos"))]
pub use other::*;
