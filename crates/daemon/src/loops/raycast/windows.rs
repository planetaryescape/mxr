use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_graphics::{kCGNullWindowID, CGWindowListCopyWindowInfo, CGWindowListOption};
use std::collections::HashSet;

type Window = CFDictionary<CFString, CFType>;

pub(super) fn floating_windows_of(app: &str) -> HashSet<i64> {
    on_screen()
        .iter()
        .flat_map(|windows| windows.iter())
        .filter(|window| text(window, "kCGWindowOwnerName").is_some_and(|owner| owner == app))
        .filter(|window| number(window, "kCGWindowLayer").is_some_and(|layer| layer > 0))
        .filter_map(|window| number(&window, "kCGWindowNumber"))
        .collect()
}

#[expect(
    unsafe_code,
    reason = "CGWindowListCopyWindowInfo returns an untyped array; Apple documents it as dictionaries with string keys"
)]
fn on_screen() -> Option<CFRetained<CFArray<Window>>> {
    let windows =
        CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly, kCGNullWindowID)?;
    Some(unsafe { CFRetained::cast_unchecked(windows) })
}

fn text(window: &Window, key: &'static str) -> Option<String> {
    let value = window.get(&CFString::from_static_str(key))?;
    Some(value.downcast_ref::<CFString>()?.to_string())
}

fn number(window: &Window, key: &'static str) -> Option<i64> {
    let value = window.get(&CFString::from_static_str(key))?;
    value.downcast_ref::<CFNumber>()?.as_i64()
}
