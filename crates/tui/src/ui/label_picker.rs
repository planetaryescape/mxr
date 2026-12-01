use mxr_core::types::Label;
use nucleo::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo::{Config, Matcher, Utf32Str};
use ratatui::prelude::*;
use ratatui::widgets::*;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelPickerMode {
    Apply,
    Move,
    Route,
}

pub struct LabelPicker {
    pub visible: bool,
    pub input: String,
    pub labels: Vec<Label>,
    pub applied: HashSet<String>,
    pub partly: HashSet<String>,
    pub filtered: Vec<usize>,
    pub selected: usize,
    pub mode: LabelPickerMode,
}

impl Default for LabelPicker {
    fn default() -> Self {
        Self {
            visible: false,
            input: String::new(),
            labels: Vec::new(),
            applied: HashSet::new(),
            partly: HashSet::new(),
            filtered: Vec::new(),
            selected: 0,
            mode: LabelPickerMode::Apply,
        }
    }
}

impl LabelPicker {
    pub fn open(
        &mut self,
        mut labels: Vec<Label>,
        applied: HashSet<String>,
        partly: HashSet<String>,
        mode: LabelPickerMode,
    ) {
        labels.sort_by_key(|label| {
            (
                !applied.contains(&label.name),
                !partly.contains(&label.name),
            )
        });
        self.applied = applied;
        self.partly = partly;
        self.visible = true;
        self.input.clear();
        self.selected = 0;
        self.labels = labels;
        self.mode = mode;
        self.update_filtered();
    }

    pub fn close(&mut self) {
        self.visible = false;
        self.input.clear();
        self.labels.clear();
        self.applied.clear();
        self.partly.clear();
        self.filtered.clear();
    }

    pub fn on_char(&mut self, c: char) {
        self.input.push(c);
        self.selected = 0;
        self.update_filtered();
    }

    pub fn on_backspace(&mut self) {
        self.input.pop();
        self.selected = 0;
        self.update_filtered();
    }

    pub fn select_next(&mut self) {
        if !self.filtered.is_empty() {
            self.selected = (self.selected + 1) % self.filtered.len();
        }
    }

    pub fn select_prev(&mut self) {
        if !self.filtered.is_empty() {
            self.selected = self
                .selected
                .checked_sub(1)
                .unwrap_or(self.filtered.len() - 1);
        }
    }

    pub fn confirm(&mut self) -> Option<String> {
        if let Some(&idx) = self.filtered.get(self.selected) {
            let name = self.labels[idx].name.clone();
            self.close();
            Some(name)
        } else {
            None
        }
    }

    fn update_filtered(&mut self) {
        self.filtered = filtered_indices(&self.labels, &self.input);
    }
}

fn filtered_indices(labels: &[Label], query: &str) -> Vec<usize> {
    if query.is_empty() {
        return (0..labels.len()).collect();
    }

    let query_lower = query.to_lowercase();
    let pattern = Pattern::new(
        query,
        CaseMatching::Smart,
        Normalization::Smart,
        AtomKind::Fuzzy,
    );
    let mut matcher = Matcher::new(Config::DEFAULT);
    let mut utf32_buf = Vec::new();
    let mut ranked: Vec<_> = labels
        .iter()
        .enumerate()
        .filter_map(|(index, label)| {
            let display = humanize_label(&label.name);
            let search_text = format!("{display} {}", label.name);
            let score = pattern.score(Utf32Str::new(&search_text, &mut utf32_buf), &mut matcher)?;
            Some((
                index,
                label_match_priority(display, &label.name, &query_lower),
                score,
            ))
        })
        .collect();

    ranked.sort_by(|left, right| {
        left.1
            .cmp(&right.1)
            .then_with(|| right.2.cmp(&left.2))
            .then_with(|| left.0.cmp(&right.0))
    });

    ranked.into_iter().map(|(index, _, _)| index).collect()
}

fn label_match_priority(display: &str, raw: &str, query_lower: &str) -> u8 {
    if starts_with_query(display, query_lower) || starts_with_query(raw, query_lower) {
        0
    } else if has_word_prefix(display, query_lower) || has_word_prefix(raw, query_lower) {
        1
    } else {
        2
    }
}

fn starts_with_query(haystack: &str, query_lower: &str) -> bool {
    haystack.to_lowercase().starts_with(query_lower)
}

fn has_word_prefix(haystack: &str, query_lower: &str) -> bool {
    haystack
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| !word.is_empty() && word.to_lowercase().starts_with(query_lower))
}

pub fn draw(frame: &mut Frame, area: Rect, picker: &LabelPicker, theme: &crate::theme::Theme) {
    if !picker.visible {
        return;
    }

    let title = match picker.mode {
        LabelPickerMode::Apply => " Labels ",
        LabelPickerMode::Move => " Move to Label ",
        LabelPickerMode::Route => " Route to Label ",
    };

    let width = (area.width as u32 * 50 / 100).min(60) as u16;
    let height = (picker.labels.len() as u16 + 4)
        .min(area.height * 50 / 100)
        .max(6);
    let x = area.x + (area.width.saturating_sub(width)) / 2;
    let y = area.y + (area.height.saturating_sub(height)) / 2;
    let popup_area = Rect::new(x, y, width, height);

    frame.render_widget(Clear, popup_area);

    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.success));

    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    if inner.height < 2 {
        return;
    }

    let input_area = Rect::new(inner.x, inner.y, inner.width, 1);
    let input_line = Paragraph::new(format!("> {}", picker.input))
        .style(Style::default().fg(theme.text_primary));
    frame.render_widget(input_line, input_area);

    let list_area = Rect::new(
        inner.x,
        inner.y + 1,
        inner.width,
        inner.height.saturating_sub(1),
    );

    let items: Vec<ListItem> = picker
        .filtered
        .iter()
        .map(|&label_idx| {
            let name = &picker.labels[label_idx].name;
            let mark = if picker.applied.contains(name) {
                "✓"
            } else if picker.partly.contains(name) {
                "-"
            } else {
                " "
            };
            ListItem::new(format!("{mark} {}", humanize_label(name)))
        })
        .collect();

    let mut state = ListState::default().with_selected(Some(picker.selected));
    let list = List::new(items).highlight_style(theme.highlight_style());
    frame.render_stateful_widget(list, list_area, &mut state);
}

fn humanize_label(name: &str) -> &str {
    match name {
        "INBOX" => "Inbox",
        "SENT" => "Sent",
        "DRAFT" => "Drafts",
        "TRASH" => "Trash",
        "SPAM" => "Spam",
        "STARRED" => "Starred",
        "IMPORTANT" => "Important",
        "UNREAD" => "Unread",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mxr_core::types::LabelKind;
    use mxr_test_support::render_to_string;

    #[test]
    fn the_selected_label_stays_in_view_past_the_bottom_of_the_list() {
        let labels = (0..30)
            .map(|index| Label {
                id: mxr_core::id::LabelId::new(),
                account_id: mxr_core::id::AccountId::new(),
                name: format!("Label {index:02}"),
                kind: LabelKind::User,
                color: None,
                provider_id: format!("label-{index:02}"),
                unread_count: 0,
                total_count: 0,
                role: None,
            })
            .collect();
        let mut picker = LabelPicker::default();
        picker.open(
            labels,
            HashSet::new(),
            HashSet::new(),
            LabelPickerMode::Apply,
        );
        for _ in 0..20 {
            picker.select_next();
        }
        let screen = render_to_string(80, 24, |frame| {
            draw(
                frame,
                Rect::new(0, 0, 80, 24),
                &picker,
                &crate::theme::Theme::default(),
            );
        });
        assert!(screen.contains("Label 20"), "{screen}");
        assert!(!screen.contains("Label 00"), "{screen}");
    }
}
