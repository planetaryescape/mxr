use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub fn parse_action_list(value: &str) -> Result<Vec<String>, serde_json::Error> {
    if value.trim_start().starts_with('[') {
        serde_json::from_str(value)
    } else {
        Ok(value.split([',', ';']).map(str::to_owned).collect())
    }
}

pub fn format_action_list(parts: &[String]) -> Result<String, serde_json::Error> {
    if parts.iter().any(|part| part.contains([',', ';'])) {
        serde_json::to_string(parts)
    } else {
        Ok(parts.join(","))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RuleAction {
    AddCategory {
        category_id: mxr_core::CategoryId,
    },
    RemoveCategory {
        category_id: mxr_core::CategoryId,
    },
    AddLabel {
        label: String,
    },
    RemoveLabel {
        label: String,
    },
    SetTreatment {
        treatment: Treatment,
    },
    Archive,
    Trash,
    Star,
    MarkRead,
    MarkUnread,
    Spam,
    Move {
        label: String,
    },
    Snooze {
        duration: SnoozeDuration,
    },
    /// Run external command with message JSON on stdin.
    ShellHook {
        command: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Treatment {
    Messages,
    #[serde(alias = "notices")]
    Updates,
    #[serde(alias = "newsletters")]
    Reading,
}

impl Treatment {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Messages => "messages",
            Self::Updates => "updates",
            Self::Reading => "reading",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SnoozeDuration {
    Hours { count: u32 },
    Days { count: u32 },
    Until { date: DateTime<Utc> },
}
