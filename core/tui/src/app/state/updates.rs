use mxr_sdk::types::{
    ModeGuideData, UpdateLineData, UpdateSourceSettingData, UpdatesDigestData, UpdatesLetGoData,
};

pub const ROUTINE_SHOWN: usize = 4;

#[derive(Debug, Clone, Copy)]
pub enum UpdatesRow<'a> {
    Line(&'a UpdateLineData),
    MoreRoutine(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatesTuneMenu {
    pub account_id: mxr_core::AccountId,
    pub source_key: String,
    pub source_name: String,
    pub current: UpdateSourceSettingData,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LetGoLine {
    pub account_id: mxr_core::AccountId,
    pub source_key: String,
    pub line_id: String,
}

#[derive(Debug, Clone, Default)]
pub struct UpdatesPageState {
    pub digest: Option<UpdatesDigestData>,
    pub guide: Option<ModeGuideData>,
    pub pending_refresh: bool,
    pub routine_open: bool,
    pub pending_let_go_preview: bool,
    pub let_go_line: Option<LetGoLine>,
    pub let_go_preview: Option<UpdatesLetGoData>,
    pub tune: Option<UpdatesTuneMenu>,
    pub last_copied: Option<String>,
    pub pending_latest_code: bool,
    pub peek: Option<String>,
}

impl UpdatesPageState {
    pub fn rows(&self) -> Vec<UpdatesRow<'_>> {
        let Some(digest) = &self.digest else {
            return Vec::new();
        };
        let mut rows: Vec<UpdatesRow<'_>> = digest
            .needs_a_look
            .iter()
            .chain(&digest.changed)
            .map(UpdatesRow::Line)
            .collect();
        let shown = if self.routine_open {
            digest.routine.len()
        } else {
            digest.routine.len().min(ROUTINE_SHOWN)
        };
        rows.extend(digest.routine[..shown].iter().map(UpdatesRow::Line));
        if shown < digest.routine.len() {
            rows.push(UpdatesRow::MoreRoutine(digest.routine.len() - shown));
        }
        rows
    }

    pub fn row_count(&self) -> usize {
        self.rows().len()
    }

    pub fn remove_line(&mut self, line_id: &str) {
        if let Some(digest) = self.digest.as_mut() {
            for section in [
                &mut digest.needs_a_look,
                &mut digest.changed,
                &mut digest.routine,
            ] {
                section.retain(|line| line.id != line_id);
            }
        }
    }

    pub fn clear_digest(&mut self) {
        if let Some(digest) = self.digest.as_mut() {
            digest.needs_a_look.clear();
            digest.changed.clear();
            digest.routine.clear();
        }
    }

    pub fn set_message_pinned(&mut self, message_id: &mxr_core::id::MessageId, pinned: bool) {
        if let Some(digest) = self.digest.as_mut() {
            for section in [
                &mut digest.needs_a_look,
                &mut digest.changed,
                &mut digest.routine,
            ] {
                for line in section.iter_mut() {
                    if line.latest_message_id.as_ref() == Some(message_id) {
                        line.latest_message_pinned = pinned;
                    }
                }
            }
        }
    }

    pub fn remove_message(&mut self, message_id: &mxr_core::id::MessageId) {
        if let Some(digest) = self.digest.as_mut() {
            for section in [
                &mut digest.needs_a_look,
                &mut digest.changed,
                &mut digest.routine,
            ] {
                section.retain(|line| {
                    line.latest_message_id.as_ref() != Some(message_id)
                        && line.fact_message_id.as_ref() != Some(message_id)
                });
            }
        }
    }
}
