use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "settings.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed_update: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom: Option<u16>,
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let draft: PathBuf = path.with_extension("json.tmp");
        std::fs::write(&draft, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(&draft, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_choice_is_read_back_and_a_broken_file_means_defaults() {
        let dir = std::env::temp_dir().join(format!("mxr-desktop-settings-{}", std::process::id()));
        let path = dir.join("nested").join(FILE_NAME);
        assert_eq!(Settings::load(&path), Settings::default());
        let chosen = Settings {
            shortcut: Some("shift+super+KeyM".into()),
            installed_update: None,
            zoom: Some(125),
        };
        chosen.save(&path).unwrap();
        assert_eq!(Settings::load(&path), chosen);
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
