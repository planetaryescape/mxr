use crate::mxr_cli::KeyRow;
use serde::Deserialize;
use std::sync::OnceLock;
use tauri::menu::{Menu, MenuItem, SubmenuBuilder, HELP_SUBMENU_ID, WINDOW_SUBMENU_ID};
use tauri::{AppHandle, Runtime, Url};

use crate::zoom::Zoom;

pub const CHECK_FOR_UPDATES_ID: &str = "app.check-for-updates";

const DEFINITION: &str = include_str!("../../../../core/keymap/keymap.toml");

struct Entry {
    ids: &'static [&'static str],
    title: Option<&'static str>,
    accelerator: Option<&'static str>,
}

const fn entry(ids: &'static [&'static str]) -> Entry {
    Entry {
        ids,
        title: None,
        accelerator: None,
    }
}

const fn titled(ids: &'static [&'static str], title: &'static str) -> Entry {
    Entry {
        ids,
        title: Some(title),
        accelerator: None,
    }
}

const fn chord(
    ids: &'static [&'static str],
    title: &'static str,
    accelerator: &'static str,
) -> Entry {
    Entry {
        ids,
        title: Some(title),
        accelerator: Some(accelerator),
    }
}

const APP: &[&[Entry]] = &[&[chord(&["nav.settings"], "Settings…", "CmdOrCtrl+,")]];

const FILE: &[&[Entry]] = &[
    &[chord(&["shell.compose"], "New Message", "CmdOrCtrl+N")],
    &[entry(&["mail.sync"])],
];

const EDIT: &[&[Entry]] = &[&[entry(&["shell.search-palette"]), entry(&["list.filter"])]];

const VIEW: &[&[Entry]] = &[
    &[
        entry(&["shell.command-palette"]),
        entry(&["assistant.toggle"]),
    ],
    &[
        titled(&["reader.view-reader"], "Reader View"),
        titled(&["reader.view-html"], "Formatted View"),
        entry(&["reader.fullscreen"]),
    ],
];

const MESSAGE: &[&[Entry]] = &[
    &[
        entry(&["mail.reply", "messages.reply", "now.reply"]),
        entry(&["mail.reply-all", "messages.reply-all", "now.reply-all"]),
        entry(&["mail.forward", "now.forward"]),
    ],
    &[
        titled(
            &["todo.done", "messages.done", "now.done", "focus.done"],
            "Done",
        ),
        entry(&[
            "mail.snooze",
            "todo.schedule",
            "messages.reply-later",
            "focus.snooze",
            "reading.later",
            "reading.reader-later",
        ]),
        titled(
            &[
                "mail.make-todo",
                "messages.to-do",
                "now.to-do",
                "updates.needs-me",
                "archive.make-todo",
            ],
            "Add to Todos",
        ),
        entry(&["mail.archive"]),
    ],
    &[entry(&["modes.move"]), entry(&["mail.move"])],
    &[
        entry(&["mail.star"]),
        entry(&["mail.mark-read"]),
        entry(&["mail.mark-unread"]),
    ],
    &[
        entry(&["mail.unsubscribe"]),
        entry(&["mail.spam"]),
        entry(&["mail.trash"]),
    ],
    &[entry(&["mail.undo"])],
];

const HELP: &[&[Entry]] = &[&[entry(&["shell.help"])]];

pub const DOCUMENTATION_ID: &str = "help.documentation";
pub const DOCUMENTATION_URL: &str = "https://mxr.sh/guides/desktop-app/";
pub const NEW_MESSAGE_ID: &str = "shell.compose";

pub const ZOOM_IN_TITLE: &str = "Zoom In";
pub const ZOOM_IN_UNSHIFTED_TITLE: &str = "Zoom In Without Shift";

const ZOOM: &[(&str, &str, &str, Zoom)] = &[
    (
        "view.actual-size",
        "Actual Size",
        "CmdOrCtrl+0",
        Zoom::Actual,
    ),
    ("view.zoom-in", ZOOM_IN_TITLE, ZOOM_IN_KEY, Zoom::In),
    #[cfg(target_os = "macos")]
    (
        "view.zoom-in-unshifted",
        ZOOM_IN_UNSHIFTED_TITLE,
        "CmdOrCtrl+=",
        Zoom::In,
    ),
    ("view.zoom-out", "Zoom Out", "CmdOrCtrl+-", Zoom::Out),
];

#[cfg(target_os = "macos")]
const ZOOM_IN_KEY: &str = "CmdOrCtrl+Shift+=";
#[cfg(not(target_os = "macos"))]
const ZOOM_IN_KEY: &str = "CmdOrCtrl+=";

const RESERVED: &[&str] = &[
    "a", "c", "v", "x", "z", "w", "n", "q", ",", "h", "m", "0", "=", "+", "-",
];

pub fn zoom(id: &str) -> Option<Zoom> {
    ZOOM.iter()
        .find(|(item, ..)| *item == id)
        .map(|(.., zoom)| *zoom)
}

#[derive(Debug, Deserialize)]
struct Definition {
    action: Vec<DefinedAction>,
}

#[derive(Debug, Deserialize)]
struct DefinedAction {
    id: String,
    label: String,
    #[serde(default)]
    keys: Vec<String>,
    #[serde(default)]
    scopes: Vec<String>,
    clients: Option<Vec<String>>,
}

impl DefinedAction {
    fn on_web(&self) -> bool {
        self.clients
            .as_ref()
            .is_none_or(|clients| clients.iter().any(|client| client == "web"))
    }

    fn global(&self) -> bool {
        self.scopes.is_empty() || self.scopes.iter().any(|scope| scope == "global")
    }

    fn place_key(&self) -> Option<&str> {
        self.keys.first()?.strip_prefix("g ")
    }

    fn accelerator(&self) -> Option<String> {
        self.keys.iter().find_map(|key| {
            let rest = key.strip_prefix("Mod+")?;
            let (shift, key) = match rest.strip_prefix("Shift+") {
                Some(key) => ("Shift+", key),
                None => ("", rest),
            };
            if key.chars().count() != 1 || RESERVED.contains(&key.to_lowercase().as_str()) {
                return None;
            }
            Some(format!("CmdOrCtrl+{shift}{}", key.to_uppercase()))
        })
    }
}

fn definition() -> &'static Definition {
    static PARSED: OnceLock<Definition> = OnceLock::new();
    PARSED.get_or_init(|| toml::from_str(DEFINITION).expect("core/keymap/keymap.toml must parse"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub ids: Vec<String>,
    pub title: String,
    pub accelerator: Option<String>,
    pub key: Option<String>,
}

impl Command {
    pub fn id(&self) -> &str {
        &self.ids[0]
    }
}

#[derive(Debug)]
pub struct Section {
    pub title: &'static str,
    pub groups: Vec<Vec<Command>>,
}

fn command(action: &DefinedAction) -> Command {
    let accelerator = action.accelerator();
    Command {
        ids: vec![action.id.clone()],
        title: action.label.clone(),
        key: action
            .keys
            .first()
            .filter(|_| accelerator.is_none())
            .cloned(),
        accelerator,
    }
}

fn web_action(id: &str) -> Option<&'static DefinedAction> {
    definition()
        .action
        .iter()
        .find(|action| action.id == id && action.on_web())
}

fn listed(groups: &[&[Entry]]) -> Vec<Vec<Command>> {
    groups
        .iter()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let defined = command(web_action(entry.ids[0])?);
                    Some(Command {
                        ids: entry.ids.iter().map(|id| id.to_string()).collect(),
                        title: entry.title.map_or(defined.title, str::to_string),
                        key: defined.key.filter(|_| entry.accelerator.is_none()),
                        accelerator: entry
                            .accelerator
                            .map(str::to_string)
                            .or(defined.accelerator),
                    })
                })
                .collect()
        })
        .collect()
}

fn go() -> Vec<Vec<Command>> {
    let places = || {
        definition()
            .action
            .iter()
            .filter(|action| action.on_web() && action.global() && action.id != "nav.settings")
            .filter_map(|action| Some((action, action.place_key()?)))
            .filter(|(_, key)| *key != "g" && !key.starts_with(|c: char| c.is_ascii_digit()))
    };
    let tool = |key: &str| key.starts_with(|c: char| c.is_ascii_uppercase());
    vec![
        places()
            .filter(|(_, key)| !tool(key))
            .map(|(action, _)| command(action))
            .collect(),
        places()
            .filter(|(_, key)| tool(key))
            .map(|(action, _)| command(action))
            .collect(),
    ]
}

pub fn sections() -> &'static [Section] {
    static SECTIONS: OnceLock<Vec<Section>> = OnceLock::new();
    SECTIONS.get_or_init(|| {
        [
            ("mxr", listed(APP)),
            ("File", listed(FILE)),
            ("Edit", listed(EDIT)),
            ("View", listed(VIEW)),
            ("Go", go()),
            ("Message", listed(MESSAGE)),
            ("Help", listed(HELP)),
        ]
        .into_iter()
        .map(|(title, groups)| Section { title, groups })
        .collect()
    })
}

fn commands() -> impl Iterator<Item = &'static Command> {
    sections()
        .iter()
        .flat_map(|section| section.groups.iter().flatten())
}

pub fn find(id: &str) -> Option<&'static Command> {
    commands().find(|command| command.id() == id)
}

pub fn shown_keys(rows: Option<&[KeyRow]>) -> Vec<(&'static str, Option<String>)> {
    commands()
        .filter(|command| command.accelerator.is_none())
        .map(|command| {
            let key = match rows {
                None => command.key.clone(),
                Some(rows) => {
                    let usable = || {
                        rows.iter()
                            .filter(|row| row.action == command.id() && !row.off && !row.mac_only)
                    };
                    usable()
                        .find(|row| Some(&row.key) == command.key.as_ref())
                        .or_else(|| usable().next())
                        .map(|row| row.key.clone())
                }
            };
            (command.title.as_str(), key)
        })
        .collect()
}

/// The text muda needs to show `title` as written. muda reads a lone `&` as a
/// mnemonic marker and drops it (on macOS too, where there are no mnemonics),
/// so "Focus & reply" would show as "Focus  reply"; `&&` shows one `&`.
/// App Shortcuts matches the shown title, so it has to be the label.
fn menu_text(title: &str) -> String {
    title.replace('&', "&&")
}

fn with_section<'m, R: Runtime>(
    app: &'m AppHandle<R>,
    mut builder: SubmenuBuilder<'m, R, AppHandle<R>>,
    title: &str,
) -> tauri::Result<SubmenuBuilder<'m, R, AppHandle<R>>> {
    let groups = sections()
        .iter()
        .filter(|section| section.title == title)
        .flat_map(|section| &section.groups);
    for (index, group) in groups.enumerate() {
        if index > 0 {
            builder = builder.separator();
        }
        for command in group {
            builder = builder.item(&MenuItem::with_id(
                app,
                command.id(),
                menu_text(&command.title),
                true,
                command.accelerator.as_deref(),
            )?);
        }
    }
    Ok(builder)
}

pub fn build<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let menu = Menu::new(app)?;
    #[cfg(target_os = "macos")]
    {
        let about = SubmenuBuilder::new(app, app.package_info().name.clone())
            .about(None)
            .item(&MenuItem::with_id(
                app,
                CHECK_FOR_UPDATES_ID,
                "Check for Updates…",
                true,
                None::<&str>,
            )?)
            .separator();
        menu.append(
            &with_section(app, about, "mxr")?
                .separator()
                .services()
                .separator()
                .hide()
                .hide_others()
                .show_all()
                .separator()
                .quit()
                .build()?,
        )?;
    }
    let file = with_section(app, SubmenuBuilder::new(app, "File"), "File")?.separator();
    #[cfg(target_os = "macos")]
    let file = file.close_window();
    #[cfg(not(target_os = "macos"))]
    let file = with_section(app, file, "mxr")?.separator().quit();
    menu.append(&file.build()?)?;
    let edit = SubmenuBuilder::new(app, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .separator();
    menu.append(&with_section(app, edit, "Edit")?.build()?)?;
    let mut view = with_section(app, SubmenuBuilder::new(app, "View"), "View")?.separator();
    for (id, title, key, _) in ZOOM {
        view = view.item(&MenuItem::with_id(app, *id, *title, true, Some(*key))?);
    }
    #[cfg(target_os = "macos")]
    let view = view.separator().fullscreen();
    menu.append(&view.build()?)?;
    for title in ["Go", "Message"] {
        menu.append(&with_section(app, SubmenuBuilder::new(app, title), title)?.build()?)?;
    }
    menu.append(
        &SubmenuBuilder::with_id(app, WINDOW_SUBMENU_ID, "Window")
            .minimize()
            .maximize()
            .build()?,
    )?;
    menu.append(
        &with_section(
            app,
            SubmenuBuilder::with_id(app, HELP_SUBMENU_ID, "Help"),
            "Help",
        )?
        .item(&MenuItem::with_id(
            app,
            DOCUMENTATION_ID,
            "mxr Documentation",
            true,
            None::<&str>,
        )?)
        .build()?,
    )?;
    Ok(menu)
}

pub fn menu_action_script(bridge: &Url, ids: &[String]) -> Option<String> {
    let origin = bridge.origin().ascii_serialization();
    let origin = serde_json::to_string(&origin).ok()?;
    let ids = serde_json::to_string(ids).ok()?;
    Some(format!(
        "(function(o,ids){{if(location.origin===o&&window.mxrMenuReady===true)\
         {{window.dispatchEvent(new CustomEvent('mxr:menu-action',\
         {{detail:window.mxrMenuTakesList===true?ids:ids[0]}}));}}}})({origin},{ids});"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(section: &str) -> Vec<&'static str> {
        sections()
            .iter()
            .find(|s| s.title == section)
            .unwrap()
            .groups
            .iter()
            .flatten()
            .map(|command| command.title.as_str())
            .collect()
    }

    #[test]
    fn every_listed_command_is_a_web_action() {
        for entry in [APP, FILE, EDIT, VIEW, MESSAGE, HELP]
            .into_iter()
            .flatten()
            .copied()
            .flatten()
        {
            for id in entry.ids {
                assert!(
                    web_action(id).is_some(),
                    "{id} is not a web action in core/keymap/keymap.toml"
                );
            }
        }
    }

    #[test]
    fn go_lists_the_places_then_the_tools() {
        let go = &sections().iter().find(|s| s.title == "Go").unwrap().groups;
        let ids = |group: &Vec<Command>| -> Vec<String> {
            group
                .iter()
                .map(|command| command.id().to_string())
                .collect()
        };
        for place in [
            "nav.now",
            "nav.messages",
            "nav.todo",
            "nav.inbox",
            "nav.trash",
        ] {
            assert!(ids(&go[0]).contains(&place.to_string()), "{place}");
        }
        for tool in ["nav.rules", "nav.diagnostics"] {
            assert!(ids(&go[1]).contains(&tool.to_string()), "{tool}");
        }
        assert!(!ids(&go[0])
            .iter()
            .any(|id| id.starts_with("nav.saved-search")));
    }

    #[test]
    fn each_menu_holds_its_actions() {
        assert_eq!(titles("mxr"), ["Settings…"]);
        assert_eq!(titles("File"), ["New Message", "Sync now"]);
        assert_eq!(titles("Edit"), ["Search mail", "Filter this list"]);
        assert_eq!(
            titles("View"),
            [
                "Command palette",
                "Show or hide the assistant",
                "Reader View",
                "Formatted View",
                "Full-width reader",
            ]
        );
        assert_eq!(
            titles("Message"),
            [
                "Reply",
                "Reply all",
                "Forward",
                "Done",
                "Snooze…",
                "Add to Todos",
                "Archive",
                "Move to…",
                "Move to label…",
                "Star or unstar",
                "Mark read",
                "Mark unread",
                "Unsubscribe…",
                "Mark as spam",
                "Move to Trash",
                "Undo last action",
            ]
        );
        assert_eq!(titles("Help"), ["Keyboard help"]);
    }

    #[test]
    fn the_view_menu_changes_the_size_of_the_page() {
        assert_eq!(zoom("view.zoom-in"), Some(Zoom::In));
        assert_eq!(zoom("view.zoom-out"), Some(Zoom::Out));
        assert_eq!(zoom("view.actual-size"), Some(Zoom::Actual));
        assert_eq!(zoom("nav.inbox"), None);
        assert!(ZOOM.iter().all(|(id, ..)| find(id).is_none()));
    }

    #[test]
    fn an_item_that_covers_several_views_means_the_same_key_in_each() {
        for id in ["mail.reply", "mail.reply-all", "mail.forward", "todo.done"] {
            let command = find(id).unwrap();
            for id in &command.ids {
                assert_eq!(
                    web_action(id).unwrap().keys.first(),
                    command.key.as_ref(),
                    "{id}"
                );
            }
        }
    }

    #[test]
    fn the_menu_shows_the_key_that_works_now() {
        let shown = |rows: Option<&[KeyRow]>, title: &str| {
            shown_keys(rows)
                .into_iter()
                .find(|(shown, _)| *shown == title)
                .unwrap()
                .1
        };
        let row = |action: &str, key: &str| KeyRow {
            action: action.into(),
            key: key.into(),
            mac_only: false,
            off: false,
        };
        assert_eq!(shown(None, "Done").as_deref(), Some("e"));
        assert_eq!(shown(None, "Go to Now").as_deref(), Some("g h"));
        let rows = [
            row("mail.undo", "z"),
            row("mail.undo", "u"),
            row("todo.done", "d"),
            KeyRow {
                off: true,
                ..row("mail.star", "s")
            },
        ];
        assert_eq!(shown(Some(&rows), "Undo last action").as_deref(), Some("u"));
        assert_eq!(shown(Some(&rows), "Done").as_deref(), Some("d"));
        assert_eq!(shown(Some(&rows), "Star or unstar"), None);
        assert_eq!(shown(Some(&rows), "Archive"), None);
        assert!(!shown_keys(None)
            .iter()
            .any(|(title, _)| *title == "New Message" || *title == "Command palette"));
    }

    /// App Shortcuts finds a command by its title, so two commands may not
    /// share one, and a title never carries a key.
    #[test]
    fn titles_are_unique_and_name_no_key() {
        let all: Vec<_> = commands().collect();
        for command in &all {
            let same = all.iter().filter(|c| c.title == command.title).count();
            assert_eq!(same, 1, "two commands are titled {:?}", command.title);
            assert!(!command.title.contains('('), "{:?}", command.title);
        }
    }

    /// muda drops a lone `&` as a mnemonic marker, so a label's `&` is
    /// doubled to show as written.
    #[test]
    fn an_ampersand_in_a_label_is_escaped() {
        assert_eq!(menu_text("Focus & reply"), "Focus && reply");
        assert_eq!(menu_text("Go to Inbox"), "Go to Inbox");
        let focus = find("nav.focus").unwrap();
        assert_eq!(focus.title, "Focus & reply");
        assert_eq!(menu_text(&focus.title), "Focus && reply");
    }

    #[test]
    fn only_modifier_chords_become_accelerators() {
        let accelerator = |id: &str| find(id).unwrap().accelerator.clone();
        for (id, expected) in [
            ("nav.settings", "CmdOrCtrl+,"),
            ("shell.compose", "CmdOrCtrl+N"),
            ("shell.command-palette", "CmdOrCtrl+K"),
            ("assistant.toggle", "CmdOrCtrl+."),
        ] {
            assert_eq!(accelerator(id).as_deref(), Some(expected), "{id}");
        }
        for single in ["mail.archive", "mail.reply", "nav.inbox", "shell.help"] {
            assert_eq!(accelerator(single), None, "{single}");
        }
        for action in &definition().action {
            if let Some(key) = action.accelerator() {
                let letter = key.rsplit('+').next().unwrap().to_lowercase();
                assert!(!RESERVED.contains(&letter.as_str()), "{key}");
            }
        }
    }

    #[test]
    fn the_menu_script_sends_the_ids_only_to_the_ready_app() {
        let bridge = Url::parse("http://mxr.localhost:42829/#token=s3cret").unwrap();
        let script = menu_action_script(&bridge, &find("todo.done").unwrap().ids).unwrap();
        assert!(script.contains("\"http://mxr.localhost:42829\""));
        assert!(script.contains(r#"["todo.done","messages.done","now.done","focus.done"]"#));
        assert!(script.contains("mxrMenuReady===true"));
        assert!(script.contains("mxr:menu-action"));
        assert!(!script.contains("s3cret"));
    }
}
