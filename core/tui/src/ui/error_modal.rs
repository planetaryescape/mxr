use super::centered_rect;
use crate::app::ErrorModalState;
use ratatui::prelude::*;
use ratatui::widgets::*;

pub fn draw(
    frame: &mut Frame,
    area: Rect,
    error: Option<&ErrorModalState>,
    theme: &crate::theme::Theme,
) {
    let Some(error) = error else {
        return;
    };

    let popup = centered_rect(72, 58, area);
    frame.render_widget(Clear, popup);

    let block = Block::bordered()
        .title(format!(" {} ", error.title))
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.error))
        .style(Style::default().bg(theme.modal_bg));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(0), Constraint::Length(1)])
        .split(inner);

    let inner_width = chunks[0].width as usize;
    let detail_lines = wrap_error_detail(&error.detail, inner_width);
    let total_lines = detail_lines.len();
    let paragraph = Paragraph::new(detail_lines).scroll((error.scroll_offset as u16, 0));
    frame.render_widget(paragraph, chunks[0]);

    let footer = Line::from("[j/k] scroll   [Ctrl-d/u] page   [Enter] dismiss   [Esc] dismiss");
    frame.render_widget(footer, chunks[1]);

    let body_height = chunks[0].height as usize;
    if total_lines > body_height {
        let mut scrollbar_state = ScrollbarState::new(total_lines.saturating_sub(body_height))
            .position(error.scroll_offset);
        frame.render_stateful_widget(
            Scrollbar::default()
                .orientation(ScrollbarOrientation::VerticalRight)
                .begin_symbol(None)
                .end_symbol(None),
            chunks[0],
            &mut scrollbar_state,
        );
    }
}

fn wrap_error_detail(detail: &str, max_width: usize) -> Vec<Line<'static>> {
    if max_width == 0 {
        return Vec::new();
    }
    let mut wrapped = Vec::new();
    for raw_line in detail.split('\n') {
        if raw_line.is_empty() {
            wrapped.push(Line::from(String::new()));
            continue;
        }
        let mut current = String::new();
        let mut current_width = 0usize;
        for word in raw_line.split_whitespace() {
            let word_width = unicode_width::UnicodeWidthStr::width(word);
            if current.is_empty() {
                if word_width <= max_width {
                    current.push_str(word);
                    current_width = word_width;
                } else {
                    push_broken_token(
                        word,
                        max_width,
                        &mut wrapped,
                        &mut current,
                        &mut current_width,
                    );
                }
            } else if current_width + 1 + word_width <= max_width {
                current.push(' ');
                current.push_str(word);
                current_width += 1 + word_width;
            } else {
                wrapped.push(Line::from(std::mem::take(&mut current)));
                current_width = 0;
                if word_width <= max_width {
                    current.push_str(word);
                    current_width = word_width;
                } else {
                    push_broken_token(
                        word,
                        max_width,
                        &mut wrapped,
                        &mut current,
                        &mut current_width,
                    );
                }
            }
        }
        if !current.is_empty() {
            wrapped.push(Line::from(current));
        }
    }
    wrapped
}

fn push_broken_token(
    token: &str,
    max_width: usize,
    wrapped: &mut Vec<Line<'static>>,
    current: &mut String,
    current_width: &mut usize,
) {
    for ch in token.chars() {
        let ch_width = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if *current_width + ch_width > max_width && !current.is_empty() {
            wrapped.push(Line::from(std::mem::take(current)));
            *current_width = 0;
        }
        current.push(ch);
        *current_width += ch_width;
    }
}
