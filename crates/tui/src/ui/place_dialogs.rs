use mxr_client::types::{AccountSummaryData, SenderKindData};
use ratatui::prelude::*;
use ratatui::widgets::*;

use crate::app::{PendingSweepConfirm, SenderKindMenu};
use crate::ui::centered_rect_fixed_height;
use crate::ui::sanitize::{one_line, truncate};

pub fn draw_sweep_confirm(
    frame: &mut Frame,
    area: Rect,
    confirm: Option<&PendingSweepConfirm>,
    accounts: &[AccountSummaryData],
    theme: &crate::theme::Theme,
) {
    let Some(confirm) = confirm else {
        return;
    };
    let preview = &confirm.preview;
    let height = u16::try_from(preview.sample_subjects.len()).unwrap_or(5)
        + 10
        + u16::from(preview.elsewhere_excluded > 0);
    let popup = centered_rect_fixed_height(64, height, area);
    frame.render_widget(Clear, popup);
    let block = Block::bordered()
        .title(format!(
            " Sweep {} in Notices ",
            one_line(&confirm.target.sender_email)
        ))
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.warning))
        .style(Style::default().bg(theme.modal_bg));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let mut lines = vec![Line::from(format!(
        "Archive {}{}.",
        plural(preview.count, "message", "messages"),
        if preview.pinned_excluded > 0 {
            format!(
                "; {} stays",
                plural(preview.pinned_excluded, "pinned message", "pinned messages")
            )
        } else {
            String::new()
        }
    ))];
    if preview.elsewhere_excluded > 0 {
        lines.push(Line::from(format!(
            "{} until you are done in the other mode too.",
            plural(preview.elsewhere_excluded, "message stays", "messages stay")
        )));
    }
    let subject_width = (inner.width as usize).saturating_sub(2);
    let account_prefix = "Account: ";
    let account_width = (inner.width as usize).saturating_sub(Line::from(account_prefix).width());
    let account = accounts
        .iter()
        .find(|account| account.account_id == confirm.target.account_id)
        .map_or_else(
            || "unknown account".into(),
            |account| {
                let name = one_line(&account.name);
                let email = one_line(&account.email);
                let identity = if name.trim().is_empty() || name == email {
                    email.clone()
                } else {
                    format!("{name} <{email}>")
                };
                if Line::from(identity.as_str()).width() > account_width {
                    email
                } else {
                    identity
                }
            },
        );
    lines.push(Line::from(format!(
        "{account_prefix}{}",
        truncate(&account, account_width)
    )));
    lines.push(Line::from(""));
    for subject in &preview.sample_subjects {
        lines.push(Line::from(Span::styled(
            format!("  {}", truncate(&one_line(subject), subject_width)),
            Style::default().fg(theme.text_secondary),
        )));
    }
    lines.push(Line::from(""));
    let button = |label: String, focused: bool| {
        let style = if focused {
            Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
        } else {
            Style::default().fg(theme.text_secondary)
        };
        Span::styled(format!("[ {label} ]"), style)
    };
    lines.push(Line::from(vec![
        button("Cancel".into(), !confirm.sweep_focused),
        Span::raw("  "),
        button(
            format!("Archive {}", plural(preview.count, "message", "messages")),
            confirm.sweep_focused,
        ),
    ]));
    lines.push(Line::from(Span::styled(
        "Tab switches, Enter chooses, Esc cancels; u undoes a sweep",
        Style::default().fg(theme.text_muted),
    )));
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

pub const SENDER_KIND_CHOICES: [(char, Option<SenderKindData>, &str); 5] = [
    ('m', Some(SenderKindData::People), "People: on the desk"),
    ('r', Some(SenderKindData::Reading), "Newsletters"),
    ('u', Some(SenderKindData::PaperTrail), "Notices"),
    ('d', Some(SenderKindData::ScreenedOut), "Screened out"),
    ('a', None, "Automatic: let the rules decide"),
];

pub fn draw_sender_kind_menu(
    frame: &mut Frame,
    area: Rect,
    menu: Option<&SenderKindMenu>,
    theme: &crate::theme::Theme,
) {
    let Some(menu) = menu else {
        return;
    };
    let popup = centered_rect_fixed_height(52, 14, area);
    frame.render_widget(Clear, popup);
    let block = Block::bordered()
        .title(" Move sender to… ")
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.accent))
        .style(Style::default().bg(theme.modal_bg));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    let mut lines = vec![
        Line::from(Span::styled(
            truncate(&one_line(&menu.display), usize::from(inner.width)),
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            truncate(&one_line(&menu.current.reason), usize::from(inner.width)),
            Style::default().fg(theme.text_muted),
        )),
        Line::from(""),
    ];
    for (index, (key, kind, label)) in SENDER_KIND_CHOICES.into_iter().enumerate() {
        let current = kind == Some(menu.current.kind) && menu.current.corrected
            || kind.is_none() && !menu.current.corrected;
        let lit = index == menu.selected;
        lines.push(Line::from(vec![
            Span::raw(if lit { "\u{203a} " } else { "  " }),
            Span::styled(format!("{key}  "), Style::default().fg(theme.accent)),
            Span::styled(
                label,
                if lit {
                    Style::default().add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                },
            ),
            Span::styled(
                if current { "  (now)" } else { "" },
                Style::default().fg(theme.text_muted),
            ),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Applies to this sender's future mail.",
        Style::default().fg(theme.text_muted),
    )));
    lines.push(Line::from(Span::styled(
        "j/k move, Enter picks, Esc closes.",
        Style::default().fg(theme.text_muted),
    )));
    frame.render_widget(Paragraph::new(lines), inner);
}

fn plural(n: u32, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::SweepTarget;
    use mxr_client::types::{MailPlaceData, SweepPreviewData};
    use mxr_core::AccountId;
    use mxr_test_support::render_to_string;
    #[test]
    fn sender_picker_shows_the_reason_and_all_key_hints() {
        let menu = SenderKindMenu {
            account_id: AccountId::new(),
            sender_email: "news@example.com".into(),
            display: "News".into(),
            current: mxr_client::types::MailKindData {
                kind: SenderKindData::Reading,
                rule: mxr_client::types::KindRuleData::ListUnsubscribe,
                reason: "Here because: you subscribed.".into(),
                corrected: false,
            },
            selected: 0,
        };
        let rendered = render_to_string(80, 24, |frame| {
            draw_sender_kind_menu(
                frame,
                Rect::new(0, 0, 80, 24),
                Some(&menu),
                &crate::theme::Theme::default(),
            );
        });
        assert_eq!(rendered.to_lowercase().matches("here because:").count(), 1);
        assert!(rendered.contains("Here because: you subscribed."));
        assert!(rendered.contains("u  Notices"));
        assert!(rendered.contains("j/k move, Enter picks, Esc closes."));
    }

    #[test]
    fn the_sweep_preview_names_the_count_and_the_pins_that_stay() {
        let confirm = PendingSweepConfirm {
            target: SweepTarget {
                account_id: AccountId::new(),
                sender_email: "receipts@shop.example".into(),
            },
            preview: SweepPreviewData {
                place: MailPlaceData::PaperTrail,
                sender_email: Some("receipts@shop.example".into()),
                count: 13,
                pinned_excluded: 1,
                elsewhere_excluded: 2,
                senders: vec![],
                sample_subjects: vec!["Receipt 14".into()],
                preview_token: Some("tok".into()),
            },
            sweep_focused: true,
        };
        let rendered = render_to_string(100, 30, |frame| {
            draw_sweep_confirm(
                frame,
                Rect::new(0, 0, 100, 30),
                Some(&confirm),
                &[],
                &crate::theme::Theme::default(),
            );
        });
        assert!(
            rendered.contains("Archive 13 messages; 1 pinned message stays."),
            "{rendered}"
        );
        assert!(
            rendered.contains("2 messages stay until you are done in the other mode too."),
            "{rendered}"
        );
        assert!(rendered.contains("Receipt 14"));
    }
}
