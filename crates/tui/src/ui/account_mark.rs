use crate::theme::Theme;
use mxr_client::types::AccountSummaryData;
use mxr_core::{AccountColor, AccountId};
use ratatui::prelude::*;
use std::collections::HashMap;

pub const CHIP_WIDTH: usize = 5;

/// How the terminal can show the chip. `Plain` covers `NO_COLOR` and any
/// terminal that advertises neither 24-bit nor 256 colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChipDepth {
    #[default]
    Truecolor,
    Indexed,
    Plain,
}

impl ChipDepth {
    pub fn from_env() -> Self {
        if std::env::var_os("NO_COLOR").is_some() {
            return Self::Plain;
        }
        let colorterm = std::env::var("COLORTERM").unwrap_or_default();
        let colorterm = colorterm.to_ascii_lowercase();
        if colorterm.contains("truecolor") || colorterm.contains("24bit") {
            return Self::Truecolor;
        }
        let term = std::env::var("TERM").unwrap_or_default();
        if term.contains("256color") {
            Self::Indexed
        } else {
            Self::Plain
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    name: String,
    email: String,
    identity: Option<(AccountColor, String)>,
}

#[derive(Debug, Clone, Default)]
pub struct AccountMarks {
    entries: HashMap<AccountId, Entry>,
    shown: bool,
    depth: ChipDepth,
}

impl AccountMarks {
    pub fn from_accounts(accounts: &[AccountSummaryData], scoped: bool, depth: ChipDepth) -> Self {
        let enabled = accounts.iter().filter(|account| account.enabled).count();
        let has_identity = accounts.iter().any(|account| account.identity.is_some());
        let entries = accounts
            .iter()
            .map(|account| {
                let identity = account
                    .identity
                    .as_ref()
                    .map(|identity| (identity.color, identity.tag.clone()));
                (
                    account.account_id.clone(),
                    Entry {
                        name: account.name.clone(),
                        email: account.email.clone(),
                        identity,
                    },
                )
            })
            .collect();
        Self {
            entries,
            shown: enabled > 1 && !scoped && has_identity,
            depth,
        }
    }

    pub fn shown(&self) -> bool {
        self.shown
    }

    pub fn column_width(&self) -> usize {
        if self.shown {
            CHIP_WIDTH
        } else {
            0
        }
    }

    pub fn row_cell(&self, account_id: &AccountId, theme: &Theme) -> Option<Vec<Span<'static>>> {
        if !self.shown {
            return None;
        }
        Some(
            self.chip(account_id, theme)
                .unwrap_or_else(|| vec![Span::raw(" ".repeat(CHIP_WIDTH))]),
        )
    }

    pub fn chip(&self, account_id: &AccountId, theme: &Theme) -> Option<Vec<Span<'static>>> {
        let (color, tag) = self.entries.get(account_id)?.identity.as_ref()?;
        Some(chip_spans(tag, *color, self.depth, &theme.account))
    }

    pub fn name_and_email(&self, account_id: &AccountId) -> Option<(&str, &str)> {
        self.entries
            .get(account_id)
            .map(|entry| (entry.name.as_str(), entry.email.as_str()))
    }
}

fn chip_spans(
    tag: &str,
    color: AccountColor,
    depth: ChipDepth,
    palette: &crate::theme::AccountPalette,
) -> Vec<Span<'static>> {
    match depth {
        ChipDepth::Plain => vec![Span::styled(
            format!("{:<width$}", format!("[{tag}]"), width = CHIP_WIDTH),
            Style::default().bold(),
        )],
        ChipDepth::Truecolor => vec![
            Span::styled(
                format!("{tag:^4}"),
                Style::default()
                    .fg(palette.ink)
                    .bg(palette.fill(color))
                    .bold(),
            ),
            Span::raw(" "),
        ],
        ChipDepth::Indexed => vec![
            Span::styled(
                format!("{tag:^4}"),
                Style::default()
                    .fg(palette.indexed_ink())
                    .bg(palette.indexed_fill(color))
                    .bold(),
            ),
            Span::raw(" "),
        ],
    }
}

#[cfg(test)]
pub(crate) fn plain_marks_for_tests(accounts: &[(&AccountId, &str, &str)]) -> AccountMarks {
    let summaries: Vec<AccountSummaryData> = accounts
        .iter()
        .map(|(id, name, tag)| AccountSummaryData {
            account_id: (*id).clone(),
            key: Some(name.to_lowercase()),
            name: (*name).into(),
            email: format!("{}@example.com", name.to_lowercase()),
            provider_kind: "imap".into(),
            sync_kind: Some("imap".into()),
            send_kind: None,
            enabled: true,
            is_default: false,
            source: mxr_client::types::AccountSourceData::Config,
            editable: mxr_client::types::AccountEditModeData::Full,
            sync: None,
            send: None,
            capabilities: Default::default(),
            identity: Some(mxr_client::types::AccountIdentityData {
                color: AccountColor::Sky,
                tag: (*tag).into(),
            }),
        })
        .collect();
    AccountMarks::from_accounts(&summaries, false, ChipDepth::Plain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mxr_client::types::AccountIdentityData;

    fn account(key: &str, enabled: bool, identity: Option<AccountColor>) -> AccountSummaryData {
        let mut summary = mxr_client::types::AccountSummaryData {
            account_id: AccountId::new(),
            key: Some(key.into()),
            name: key.into(),
            email: format!("{key}@example.com"),
            provider_kind: "imap".into(),
            sync_kind: Some("imap".into()),
            send_kind: None,
            enabled,
            is_default: false,
            source: mxr_client::types::AccountSourceData::Config,
            editable: mxr_client::types::AccountEditModeData::Full,
            sync: None,
            send: None,
            capabilities: Default::default(),
            identity: None,
        };
        summary.identity = identity.map(|color| AccountIdentityData {
            color,
            tag: key.chars().next().unwrap().to_ascii_uppercase().to_string(),
        });
        summary
    }

    #[test]
    fn marks_show_only_for_several_enabled_accounts_in_an_unscoped_view() {
        let work = account("work", true, Some(AccountColor::Sky));
        let home = account("home", true, Some(AccountColor::Amber));
        let cold = account("cold", false, Some(AccountColor::Green));
        let depth = ChipDepth::Truecolor;

        assert!(AccountMarks::from_accounts(&[work.clone(), home.clone()], false, depth).shown());
        assert!(!AccountMarks::from_accounts(std::slice::from_ref(&work), false, depth).shown());
        assert!(
            !AccountMarks::from_accounts(&[work.clone(), cold.clone()], false, depth).shown(),
            "a disabled account does not count toward mixing"
        );
        assert!(!AccountMarks::from_accounts(&[work.clone(), home.clone()], true, depth).shown());
    }
}
