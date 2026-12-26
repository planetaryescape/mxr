use serde::Serialize;
use std::str::FromStr;
use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutState {
    pub keys: String,
    pub label: String,
    pub is_default: bool,
    pub active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn default_shortcut() -> Shortcut {
    Shortcut::new(
        Some(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SUPER),
        Code::KeyM,
    )
}

pub fn chosen(saved: Option<&str>, environment: Option<&str>) -> Shortcut {
    [saved, environment]
        .into_iter()
        .flatten()
        .find_map(|keys| Shortcut::from_str(keys.trim()).ok())
        .unwrap_or_else(default_shortcut)
}

pub fn parse_choice(keys: &str) -> Result<Shortcut, String> {
    let shortcut = Shortcut::from_str(keys.trim())
        .map_err(|_| "mxr can't use that key. Try a letter or a number.".to_string())?;
    let modifiers = [
        Modifiers::CONTROL,
        Modifiers::ALT,
        Modifiers::SHIFT,
        Modifiers::SUPER,
    ]
    .into_iter()
    .filter(|modifier| shortcut.mods.contains(*modifier))
    .count();
    if modifiers < 2 {
        return Err(
            "Use at least two of ⌃ ⌥ ⇧ ⌘. One alone would take a key from other apps.".to_string(),
        );
    }
    Ok(shortcut)
}

pub fn label(shortcut: &Shortcut) -> String {
    let mut label = String::new();
    for (modifier, glyph) in [
        (Modifiers::CONTROL, '⌃'),
        (Modifiers::ALT, '⌥'),
        (Modifiers::SHIFT, '⇧'),
        (Modifiers::SUPER, '⌘'),
    ] {
        if shortcut.mods.contains(modifier) {
            label.push(glyph);
        }
    }
    let code = shortcut.key.to_string();
    label.push_str(match code.as_str() {
        "ArrowUp" => "↑",
        "ArrowDown" => "↓",
        "ArrowLeft" => "←",
        "ArrowRight" => "→",
        "Backquote" => "`",
        "Backslash" => "\\",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Comma" => ",",
        "Equal" => "=",
        "Minus" => "-",
        "Period" => ".",
        "Quote" => "'",
        "Semicolon" => ";",
        "Slash" => "/",
        "Enter" => "↩",
        "Backspace" => "⌫",
        other => other
            .strip_prefix("Key")
            .or_else(|| other.strip_prefix("Digit"))
            .unwrap_or(other),
    });
    label
}

pub fn state(shortcut: &Shortcut, active: bool, error: Option<String>) -> ShortcutState {
    ShortcutState {
        keys: shortcut.into_string(),
        label: label(shortcut),
        is_default: *shortcut == default_shortcut(),
        active,
        error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_made_in_the_app_wins_over_the_environment() {
        let picked = |saved, environment| label(&chosen(saved, environment));
        assert_eq!(picked(None, None), "⌃⌥⌘M");
        assert_eq!(picked(None, Some(" super+shift+m ")), "⇧⌘M");
        assert_eq!(
            picked(Some("control+alt+KeyN"), Some("super+shift+m")),
            "⌃⌥N"
        );
        assert_eq!(picked(Some("nonsense"), Some("super+shift+m")), "⇧⌘M");
        assert_eq!(picked(Some("nonsense"), Some("")), "⌃⌥⌘M");
    }

    #[test]
    fn a_shortcut_that_other_apps_need_is_refused() {
        for keys in ["Super+KeyC", "KeyM", "Shift+KeyM", "Super+Nope", ""] {
            assert!(parse_choice(keys).is_err(), "{keys}");
        }
        for keys in ["Super+Shift+KeyM", "Control+Alt+Digit1", "ctrl+cmd+space"] {
            assert!(parse_choice(keys).is_ok(), "{keys}");
        }
    }

    #[test]
    fn the_saved_form_reads_back_as_the_same_shortcut() {
        for keys in ["Super+Shift+KeyM", "Control+Alt+Digit1", "Alt+Super+Comma"] {
            let shortcut = parse_choice(keys).unwrap();
            let state = state(&shortcut, true, None);
            assert_eq!(chosen(Some(&state.keys), None), shortcut);
            assert!(!state.is_default);
        }
        assert_eq!(label(&parse_choice("Alt+Super+Comma").unwrap()), "⌥⌘,");
    }
}
