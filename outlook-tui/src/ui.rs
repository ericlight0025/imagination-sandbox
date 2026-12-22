use chrono::{DateTime, Utc};
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap},
    Frame,
};

use crate::app::{App, InputMode};

// Tokyo Night inspired palette
const BG_DARK: Color = Color::Rgb(26, 27, 38);
const BG_SELECT: Color = Color::Rgb(41, 46, 66);
const BORDER_DIM: Color = Color::Rgb(65, 72, 104);
const BORDER_ACTIVE: Color = Color::Rgb(122, 162, 247);
const FG_MAIN: Color = Color::Rgb(192, 202, 245);
const FG_MUTED: Color = Color::Rgb(120, 124, 153);
const ACCENT_BLUE: Color = Color::Rgb(122, 162, 247);
const ACCENT_GREEN: Color = Color::Rgb(158, 206, 106);
const ACCENT_YELLOW: Color = Color::Rgb(224, 175, 104);
const ACCENT_CYAN: Color = Color::Rgb(125, 207, 255);
const ACCENT_MAGENTA: Color = Color::Rgb(187, 154, 247);

pub fn render(frame: &mut Frame, app: &App) {
    let root_area = frame.area();
    frame.render_widget(Block::default().style(Style::default().bg(BG_DARK)), root_area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // Title & sync stats bar
            Constraint::Length(1), // Saved Views strip (0 / 1 / 2 / 3)
            Constraint::Length(3), // Search input box
            Constraint::Min(8),    // Split pane: Messages + Preview
            Constraint::Length(1), // Keybinding & status footer
        ])
        .split(root_area);

    render_header(frame, chunks[0], app);
    render_views_bar(frame, chunks[1], app);
    render_search_bar(frame, chunks[2], app);
    render_body(frame, chunks[3], app);
    render_footer(frame, chunks[4], app);

    if app.mode == InputMode::Attachments {
        render_attachments_popup(frame, root_area, app);
    }
}

fn render_header(frame: &mut Frame, area: Rect, app: &App) {
    let elapsed_ms = app.last_elapsed.as_secs_f64() * 1000.0;
    let mode_tag = if app.fuzzy_active { " · Fuzzy" } else { "" };
    let right_text = format!(
        "● {} mails{} · {:.2}ms ",
        app.total_in_mailbox, mode_tag, elapsed_ms
    );

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(30), Constraint::Length(right_text.len() as u16 + 2)])
        .split(area);

    let left = Paragraph::new(Line::from(vec![
        Span::styled(
            " OUTLOOK-TUI ",
            Style::default()
                .fg(BG_DARK)
                .bg(ACCENT_BLUE)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        Span::styled(
            format!(" 📬 {} ", app.active_mailbox),
            Style::default()
                .fg(BG_DARK)
                .bg(ACCENT_MAGENTA)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" [Tab 切換信箱]", Style::default().fg(FG_MUTED)),
    ]));

    let right = Paragraph::new(Line::from(vec![Span::styled(
        right_text,
        Style::default().fg(ACCENT_GREEN),
    )]))
    .alignment(ratatui::layout::Alignment::Right);

    frame.render_widget(left, cols[0]);
    frame.render_widget(right, cols[1]);
}

fn render_views_bar(frame: &mut Frame, area: Rect, app: &App) {
    let mut spans = vec![Span::styled(" Views: ", Style::default().fg(FG_MUTED))];

    for view in &app.config.views {
        let count = app
            .view_counts
            .iter()
            .find(|(k, _)| *k == view.key)
            .map(|(_, c)| *c)
            .unwrap_or(0);
        let is_active = app.active_view_key == Some(view.key);

        let badge = format!(" [{}] {} ({}) ", view.key, view.name, count);
        let style = if is_active {
            Style::default()
                .fg(BG_DARK)
                .bg(ACCENT_CYAN)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(FG_MAIN)
        };
        spans.push(Span::styled(badge, style));
        spans.push(Span::raw(" "));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_search_bar(frame: &mut Frame, area: Rect, app: &App) {
    let is_editing = app.mode == InputMode::Search;
    let border_color = if is_editing { BORDER_ACTIVE } else { BORDER_DIM };
    let title = if is_editing {
        format!(" Fuzzy Search in {} (Esc/Enter 完成 · Ctrl+U 清除) ", app.active_mailbox)
    } else {
        format!(
            " Fuzzy Search in {} (按 / 模糊搜尋，支援跳字/拼錯字 + from: is:unread has:attachment) ",
            app.active_mailbox
        )
    };

    let mut spans = vec![
        Span::styled("/ ", Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD)),
        Span::styled(&app.query, Style::default().fg(FG_MAIN)),
    ];
    if is_editing {
        spans.push(Span::styled("█", Style::default().fg(ACCENT_BLUE)));
    } else if app.query.is_empty() {
        spans.push(Span::styled(
            "試試模糊查: projct / q4pdf / 預算定 / from:alex budgt",
            Style::default().fg(FG_MUTED),
        ));
    }

    let search = Paragraph::new(Line::from(spans)).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .title(title),
    );
    frame.render_widget(search, area);
}

fn render_body(frame: &mut Frame, area: Rect, app: &App) {
    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(42), Constraint::Percentage(58)])
        .split(area);

    render_message_list(frame, panes[0], app);
    render_preview(frame, panes[1], app);
}

fn render_message_list(frame: &mut Frame, area: Rect, app: &App) {
    let title = format!(" Messages ({} results) ", app.mails.len());
    let now = Utc::now();

    let items: Vec<ListItem> = app
        .mails
        .iter()
        .map(|mail| {
            let unread_dot = if mail.is_unread {
                Span::styled("● ", Style::default().fg(ACCENT_BLUE))
            } else {
                Span::styled("  ", Style::default().fg(FG_MUTED))
            };

            let vip_badge = if mail.is_vip(&app.config.vip_contacts) {
                Span::styled("[VIP] ", Style::default().fg(ACCENT_MAGENTA).add_modifier(Modifier::BOLD))
            } else {
                Span::raw("")
            };

            let flag_badge = if mail.is_flagged {
                Span::styled("★ ", Style::default().fg(ACCENT_YELLOW))
            } else {
                Span::raw("")
            };

            let att_badge = if mail.has_attachments() {
                Span::styled(" 📎", Style::default().fg(ACCENT_CYAN))
            } else {
                Span::raw("")
            };

            let time_str = format_relative_time(mail.received_at, now);
            let sender_style = if mail.is_unread {
                Style::default().fg(FG_MAIN).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(FG_MUTED)
            };

            let line1 = Line::from(vec![
                unread_dot,
                flag_badge,
                vip_badge,
                Span::styled(mail.from_name.clone(), sender_style),
                Span::styled(format!("  {}", time_str), Style::default().fg(FG_MUTED)),
                att_badge,
            ]);

            let mut line2_spans = vec![Span::raw("  ")];
            line2_spans.extend(highlight_spans(
                &mail.subject,
                &app.highlight_terms,
                if mail.is_unread {
                    Style::default().fg(FG_MAIN)
                } else {
                    Style::default().fg(FG_MUTED)
                },
            ));
            let line2 = Line::from(line2_spans);

            ListItem::new(vec![line1, line2])
        })
        .collect();

    let mut state = ListState::default();
    if !app.mails.is_empty() {
        state.select(Some(app.selected));
    }

    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(BORDER_DIM))
                .title(title),
        )
        .highlight_style(Style::default().bg(BG_SELECT));

    frame.render_stateful_widget(list, area, &mut state);
}

fn render_preview(frame: &mut Frame, area: Rect, app: &App) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(BORDER_DIM))
        .title(if app.denoise_enabled {
            " Preview (去噪開啟 · d 切換原始) "
        } else {
            " Preview (原始內文 · d 開啟去噪) "
        });

    let Some(mail) = app.selected_mail() else {
        let empty = Paragraph::new("沒有符合條件的信件。按 0 回到全部信件，或按 / 重新搜尋。")
            .style(Style::default().fg(FG_MUTED))
            .block(block);
        frame.render_widget(empty, area);
        return;
    };

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let att_height = if mail.has_attachments() {
        (mail.attachments.len() as u16 + 2).min(6)
    } else {
        0
    };

    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(5),
            Constraint::Length(att_height),
        ])
        .split(inner);

    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(vec![
        Span::styled("From:    ", Style::default().fg(FG_MUTED)),
        Span::styled(
            format!("{} <{}>", mail.from_name, mail.from_email),
            Style::default().fg(FG_MAIN).add_modifier(Modifier::BOLD),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled("To:      ", Style::default().fg(FG_MUTED)),
        Span::styled(mail.to_addrs.join(", "), Style::default().fg(FG_MAIN)),
    ]));
    if !mail.cc_addrs.is_empty() {
        lines.push(Line::from(vec![
            Span::styled("Cc:      ", Style::default().fg(FG_MUTED)),
            Span::styled(mail.cc_addrs.join(", "), Style::default().fg(FG_MUTED)),
        ]));
    }
    lines.push(Line::from(vec![
        Span::styled("Date:    ", Style::default().fg(FG_MUTED)),
        Span::styled(
            mail.received_at.format("%Y-%m-%d %H:%M UTC").to_string(),
            Style::default().fg(FG_MAIN),
        ),
        Span::styled(
            if mail.is_direct { "  [Direct]" } else { "  [Group/CC]" },
            Style::default().fg(if mail.is_direct { ACCENT_GREEN } else { FG_MUTED }),
        ),
    ]));
    let mut subj_spans = vec![Span::styled("Subject: ", Style::default().fg(FG_MUTED))];
    subj_spans.extend(highlight_spans(
        &mail.subject,
        &app.highlight_terms,
        Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
    ));
    lines.push(Line::from(subj_spans));
    lines.push(Line::from(Span::styled(
        "─".repeat(sections[0].width.saturating_sub(1) as usize),
        Style::default().fg(BORDER_DIM),
    )));

    let (body_str, hidden_lines) = if app.denoise_enabled {
        mail.denoised_body()
    } else {
        (mail.body_text.clone(), 0)
    };

    for raw_line in body_str.lines() {
        lines.push(Line::from(highlight_spans(
            raw_line,
            &app.highlight_terms,
            Style::default().fg(FG_MAIN),
        )));
    }

    if hidden_lines > 0 {
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled(
            format!("··· 已自動摺疊 {} 行歷史引用 / 簽名檔（按 d 展開）···", hidden_lines),
            Style::default().fg(FG_MUTED).add_modifier(Modifier::ITALIC),
        )));
    }

    let body_widget = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((app.preview_scroll, 0));
    frame.render_widget(body_widget, sections[0]);

    if mail.has_attachments() {
        let att_lines: Vec<Line> = mail
            .attachments
            .iter()
            .map(|a| {
                Line::from(vec![
                    Span::styled(" 📎 ", Style::default().fg(ACCENT_CYAN)),
                    Span::styled(&a.name, Style::default().fg(FG_MAIN)),
                    Span::styled(format!(" ({})", a.human_size()), Style::default().fg(FG_MUTED)),
                ])
            })
            .collect();
        let att_box = Paragraph::new(att_lines).block(
            Block::default()
                .borders(Borders::TOP)
                .border_style(Style::default().fg(BORDER_DIM))
                .title(format!(" Attachments ({}) · 按 a 檢視 ", mail.attachments.len())),
        );
        frame.render_widget(att_box, sections[1]);
    }
}

fn render_attachments_popup(frame: &mut Frame, area: Rect, app: &App) {
    let Some(mail) = app.selected_mail() else {
        return;
    };

    let popup_area = centered_rect(60, 40, area);
    frame.render_widget(Clear, popup_area);

    let mut lines = vec![
        Line::from(Span::styled(
            format!("信件：{}", mail.subject),
            Style::default().fg(ACCENT_CYAN).add_modifier(Modifier::BOLD),
        )),
        Line::raw(""),
    ];
    for (idx, att) in mail.attachments.iter().enumerate() {
        lines.push(Line::from(vec![
            Span::styled(format!("  {}. 📎 ", idx + 1), Style::default().fg(ACCENT_YELLOW)),
            Span::styled(&att.name, Style::default().fg(FG_MAIN).add_modifier(Modifier::BOLD)),
            Span::styled(
                format!("  ({}, {})", att.human_size(), att.content_type),
                Style::default().fg(FG_MUTED),
            ),
        ]));
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(Span::styled(
        "按 Esc 或 Enter 關閉",
        Style::default().fg(FG_MUTED),
    )));

    let popup = Paragraph::new(lines)
        .style(Style::default().bg(BG_DARK))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(BORDER_ACTIVE))
                .title(" Attachments "),
        );
    frame.render_widget(popup, popup_area);
}

fn render_footer(frame: &mut Frame, area: Rect, app: &App) {
    if let Some(msg) = &app.status_message {
        let p = Paragraph::new(Line::from(vec![
            Span::styled(" ℹ ", Style::default().fg(ACCENT_YELLOW)),
            Span::styled(msg, Style::default().fg(ACCENT_YELLOW)),
        ]));
        frame.render_widget(p, area);
        return;
    }

    let hints = Line::from(vec![
        Span::styled(" [Tab]", Style::default().fg(ACCENT_MAGENTA)),
        Span::styled(" Mailbox  ", Style::default().fg(FG_MUTED)),
        Span::styled("[0-3]", Style::default().fg(ACCENT_CYAN)),
        Span::styled(" Views  ", Style::default().fg(FG_MUTED)),
        Span::styled("[/]", Style::default().fg(ACCENT_CYAN)),
        Span::styled(" Fuzzy  ", Style::default().fg(FG_MUTED)),
        Span::styled("[j/k]", Style::default().fg(ACCENT_CYAN)),
        Span::styled(" Nav  ", Style::default().fg(FG_MUTED)),
        Span::styled("[u]", Style::default().fg(ACCENT_CYAN)),
        Span::styled(" Read  ", Style::default().fg(FG_MUTED)),
        Span::styled("[f]", Style::default().fg(ACCENT_CYAN)),
        Span::styled(" Flag  ", Style::default().fg(FG_MUTED)),
        Span::styled("[d]", Style::default().fg(ACCENT_CYAN)),
        Span::styled(" Denoise  ", Style::default().fg(FG_MUTED)),
        Span::styled("[a]", Style::default().fg(ACCENT_CYAN)),
        Span::styled(" Attach  ", Style::default().fg(FG_MUTED)),
        Span::styled("[y]", Style::default().fg(ACCENT_CYAN)),
        Span::styled(" Export  ", Style::default().fg(FG_MUTED)),
        Span::styled("[q]", Style::default().fg(ACCENT_CYAN)),
        Span::styled(" Quit", Style::default().fg(FG_MUTED)),
    ]);

    frame.render_widget(Paragraph::new(hints), area);
}

fn highlight_spans(text: &str, terms: &[String], base: Style) -> Vec<Span<'static>> {
    let active_terms: Vec<String> = terms
        .iter()
        .map(|t| t.to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();

    if active_terms.is_empty() {
        return vec![Span::styled(text.to_string(), base)];
    }

    let lower = text.to_lowercase();
    // Only highlight when byte lengths match (safe for ASCII and same-width UTF-8 case folding)
    if lower.len() != text.len() {
        return vec![Span::styled(text.to_string(), base)];
    }

    let highlight = base
        .fg(ACCENT_YELLOW)
        .add_modifier(Modifier::BOLD);

    let mut spans = Vec::new();
    let mut cursor = 0usize;

    while cursor < text.len() {
        let mut best_match: Option<(usize, usize)> = None;
        for term in &active_terms {
            if let Some(rel) = lower[cursor..].find(term.as_str()) {
                let start = cursor + rel;
                let end = start + term.len();
                if text.is_char_boundary(start) && text.is_char_boundary(end) {
                    match best_match {
                        None => best_match = Some((start, end)),
                        Some((bs, _)) if start < bs => best_match = Some((start, end)),
                        _ => {}
                    }
                }
            }
        }

        match best_match {
            Some((start, end)) => {
                if start > cursor {
                    spans.push(Span::styled(text[cursor..start].to_string(), base));
                }
                spans.push(Span::styled(text[start..end].to_string(), highlight));
                cursor = end;
            }
            None => {
                spans.push(Span::styled(text[cursor..].to_string(), base));
                break;
            }
        }
    }

    spans
}

fn format_relative_time(dt: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let diff = now.signed_duration_since(dt);
    if diff.num_hours() < 1 {
        format!("{}m ago", diff.num_minutes().max(1))
    } else if diff.num_hours() < 24 {
        format!("{}h ago", diff.num_hours())
    } else if diff.num_days() == 1 {
        "Yesterday".to_string()
    } else if diff.num_days() < 7 {
        format!("{}d ago", diff.num_days())
    } else {
        dt.format("%b %d").to_string()
    }
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}
