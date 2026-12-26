use super::{HandlerError, HandlerResult};
use mxr_keymap::{Client, KeyAction, Keymap, KeysEdit, KeysFile, ModeRemaps};
use mxr_protocol::{
    KeyActionData, KeymapData, KeysChangeData, KeysUpdateData, ResponseData, TuiKeysData,
};
use std::path::{Path, PathBuf};

pub(super) fn get() -> HandlerResult {
    get_at(&keys_toml_path())
}

pub(super) fn update(change: &KeysChangeData, dry_run: bool) -> HandlerResult {
    update_at(&keys_toml_path(), change, dry_run)
}

pub(crate) fn keys_toml_path() -> PathBuf {
    mxr_config::config_file_path()
        .parent()
        .map_or_else(|| "keys.toml".into(), |dir| dir.join("keys.toml"))
}

fn get_at(path: &Path) -> HandlerResult {
    let (keymap, _) = effective(&read(path)?);
    Ok(ResponseData::Keymap { keymap })
}

fn update_at(path: &Path, change: &KeysChangeData, dry_run: bool) -> HandlerResult {
    let _lock = mxr_config::lock_config_file_at(path).map_err(|error| {
        HandlerError::Message(format!("can't lock {}: {error}", path.display()))
    })?;
    let before = read(path)?;
    let edits = edits_of(change);
    let after = edits
        .iter()
        .try_fold(before.clone(), |text, edit| {
            mxr_keymap::edit_keys_toml(&text, edit)
        })
        .map_err(|error| {
            HandlerError::InvalidRequest(format!(
                "{error}; fix {} first (`mxr keys check` names the problem)",
                path.display()
            ))
        })?;
    let (_, already) = effective(&before);
    let (keymap, found) = effective(&after);
    let mut problems: Vec<String> = found
        .into_iter()
        .filter(|problem| !already.contains(problem))
        .collect();
    if problems.is_empty() {
        problems.extend(edits.iter().filter_map(|edit| match edit {
            KeysEdit::SetAction { id, .. } if !keymap.remapped.contains(id) => {
                Some(format!("{id}: the change didn't apply"))
            }
            _ => None,
        }));
    }
    let saved = !dry_run && problems.is_empty() && after != before;
    if saved {
        write(path, &after)?;
    }
    Ok(ResponseData::KeysUpdate {
        update: KeysUpdateData {
            saved,
            file: path.display().to_string(),
            problems,
            keymap,
        },
    })
}

fn edits_of(change: &KeysChangeData) -> Vec<KeysEdit> {
    let action = |id: &String, keys: Option<&Vec<String>>| match keys {
        Some(keys) => KeysEdit::SetAction {
            id: id.clone(),
            keys: keys.clone(),
        },
        None => KeysEdit::ResetAction { id: id.clone() },
    };
    match change {
        KeysChangeData::SetAction { id, keys } => vec![action(id, Some(keys))],
        KeysChangeData::ResetAction { id } => vec![action(id, None)],
        KeysChangeData::Actions { keys } => keys
            .iter()
            .map(|(id, keys)| action(id, keys.as_ref()))
            .collect(),
        KeysChangeData::SingleKeys { on } => vec![KeysEdit::SingleKeys(*on)],
    }
}

fn read(path: &Path) -> Result<String, HandlerError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(HandlerError::Message(format!(
            "can't read {}: {error}",
            path.display()
        ))),
    }
}

fn write(path: &Path, text: &str) -> Result<(), HandlerError> {
    let io = |error: std::io::Error| {
        HandlerError::Message(format!("can't write {}: {error}", path.display()))
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let staged = path.with_extension("toml.new");
    std::fs::write(&staged, text).map_err(io)?;
    std::fs::rename(&staged, path).map_err(io)
}

fn effective(text: &str) -> (KeymapData, Vec<String>) {
    let defaults = mxr_keymap::defaults();
    let (file, mut problems) = KeysFile::parse(text, defaults);
    if let Ok(table) = text.parse::<toml::Table>() {
        problems.extend(ModeRemaps::from_table(&table, defaults).1);
    }
    let remapped = defaults.remapped(&file.actions);
    problems.extend(
        remapped
            .problems
            .iter()
            .map(|problem| format!("[{}] {problem}", mxr_keymap::ACTIONS_SECTION)),
    );
    let mut keymap = keymap_data(&remapped.keymap);
    keymap.single_keys = file.single_keys;
    keymap.remapped = remapped.applied.keys().cloned().collect();
    keymap.problems = problems.clone();
    (keymap, problems)
}

fn keymap_data(keymap: &Keymap) -> KeymapData {
    KeymapData {
        actions: keymap.actions.iter().map(action_data).collect(),
        single_keys: true,
        remapped: Vec::new(),
        problems: Vec::new(),
    }
}

fn action_data(action: &KeyAction) -> KeyActionData {
    let is_web = action.is_for(Client::Web);
    KeyActionData {
        id: action.id.clone(),
        label: action.label.clone(),
        description: action.description.clone(),
        group: action.group.clone(),
        clients: action
            .clients
            .iter()
            .map(|client| match client {
                Client::Tui => "tui".to_string(),
                Client::Web => "web".to_string(),
            })
            .collect(),
        scopes: if is_web {
            action.web_scopes().into_iter().map(String::from).collect()
        } else {
            Vec::new()
        },
        keys: action.keys.clone(),
        mac_keys: action.mac_keys.clone(),
        palette_only: action.palette_only,
        note: action.note.clone(),
        tui: action
            .tui
            .iter()
            .map(|binding| TuiKeysData {
                name: binding.name.clone(),
                keys: binding.keys.clone(),
                contexts: binding
                    .contexts
                    .iter()
                    .into_iter()
                    .map(String::from)
                    .collect(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keymap_at(path: &Path) -> KeymapData {
        match get_at(path).unwrap() {
            ResponseData::Keymap { keymap } => keymap,
            other => panic!("not a keymap: {other:?}"),
        }
    }

    fn change(path: &Path, change: KeysChangeData, dry_run: bool) -> KeysUpdateData {
        match update_at(path, &change, dry_run).unwrap() {
            ResponseData::KeysUpdate { update } => update,
            other => panic!("not a keys update: {other:?}"),
        }
    }

    fn web_keys(keymap: &KeymapData, id: &str) -> Vec<String> {
        keymap
            .actions
            .iter()
            .find(|action| action.id == id)
            .unwrap()
            .keys
            .clone()
    }

    #[test]
    fn the_key_map_serves_keys_toml_and_the_switch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keys.toml");
        let defaults = keymap_at(&path);
        assert!(defaults.single_keys);
        assert!(defaults.remapped.is_empty());
        std::fs::write(
            &path,
            "single_keys = false\n[actions]\n\"mail.archive\" = \"%\"\n\"mail.nope\" = \"x\"\n",
        )
        .unwrap();
        let keymap = keymap_at(&path);
        assert!(!keymap.single_keys);
        assert_eq!(keymap.remapped, vec!["mail.archive"]);
        assert_eq!(web_keys(&keymap, "mail.archive"), vec!["%"]);
        assert!(
            keymap.problems.iter().any(|p| p.contains("mail.nope")),
            "{:?}",
            keymap.problems
        );
    }

    #[test]
    fn a_dry_run_previews_and_a_clash_is_never_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keys.toml");
        std::fs::write(&path, "# mine\n").unwrap();
        let set = |keys: &[&str]| KeysChangeData::SetAction {
            id: "mail.archive".into(),
            keys: keys.iter().map(|k| (*k).to_string()).collect(),
        };
        let preview = change(&path, set(&["%"]), true);
        assert!(!preview.saved);
        assert!(preview.problems.is_empty(), "{:?}", preview.problems);
        assert_eq!(web_keys(&preview.keymap, "mail.archive"), vec!["%"]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# mine\n");

        let star = web_keys(&keymap_at(&path), "mail.star")[0].clone();
        let clash = change(&path, set(&[star.as_str()]), false);
        assert!(!clash.saved);
        assert!(
            clash.problems.iter().any(|p| p.contains("mail.star")),
            "{:?}",
            clash.problems
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# mine\n");

        let saved = change(&path, set(&["%"]), false);
        assert!(saved.saved, "{:?}", saved.problems);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("# mine\n") && text.contains("\"mail.archive\" = \"%\""),
            "{text}"
        );

        let off = change(&path, KeysChangeData::SingleKeys { on: false }, false);
        assert!(off.saved && !off.keymap.single_keys);
        let reset = change(
            &path,
            KeysChangeData::ResetAction {
                id: "mail.archive".into(),
            },
            false,
        );
        assert!(reset.saved);
        assert_eq!(web_keys(&reset.keymap, "mail.archive"), vec!["e"]);
        assert!(!reset.keymap.single_keys);
    }

    #[test]
    fn two_actions_exchange_keys_and_go_back_together() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keys.toml");
        let ids = ["mail.undo", "mail.undo-chord"];
        let before = ids.map(|id| web_keys(&keymap_at(&path), id));
        let give = |keys: [Option<Vec<String>>; 2]| KeysChangeData::Actions {
            keys: ids.map(String::from).into_iter().zip(keys).collect(),
        };
        let [first, second] = before.clone().map(Some);

        let same = change(&path, give([first.clone(), first.clone()]), false);
        assert!(!same.saved && !same.problems.is_empty());
        assert!(!path.exists());

        let swapped = change(&path, give([second, first]), false);
        assert!(swapped.saved, "{:?}", swapped.problems);
        let [first, second] = before.clone();
        assert_eq!(
            ids.map(|id| web_keys(&keymap_at(&path), id)),
            [second, first]
        );

        let reset = change(&path, give([None, None]), false);
        assert!(reset.saved, "{:?}", reset.problems);
        assert_eq!(ids.map(|id| web_keys(&keymap_at(&path), id)), before);
    }

    #[test]
    fn a_malformed_keys_toml_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keys.toml");
        std::fs::write(&path, "[todo").unwrap();
        let error = update_at(&path, &KeysChangeData::SingleKeys { on: false }, false).unwrap_err();
        assert!(error.to_string().contains("not valid TOML"), "{error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[todo");
    }
}
