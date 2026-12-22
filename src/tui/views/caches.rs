use crate::config::shorten_home;
use crate::domain::{format_bytes, format_cache_estimate};
use crate::i18n::{is_zh, pad_right, tr};
use crate::tui::state::{AppState, DetailAction};
use crate::tui::theme::{Theme, mini_bar, truncate_middle, truncate_width};
use crate::tui::views::render_action_pills;
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph};

pub fn render(f: &mut Frame, area: Rect, state: &mut AppState) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .spacing(1)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(8),
            Constraint::Length(5),
        ])
        .split(area);

    render_hero_banner(f, rows[0], state);
    render_cache_list(f, rows[1], state);
    render_cache_detail(f, rows[2], state);
}

fn render_hero_banner(f: &mut Frame, area: Rect, state: &mut AppState) {
    let Some(report) = &state.report else { return };
    let block = Theme::surface_accent(Theme::PURPLE);
    let lines = vec![
        Line::from(vec![
            Span::styled(
                format!(
                    "{} {}  {} {}  ",
                    tr("开发缓存", "Caches"),
                    report.visible_caches().count(),
                    tr("实际占用", "On disk"),
                    format_bytes(report.occupied_cache_bytes()),
                ),
                Style::default().fg(Theme::TEXT),
            ),
            Span::styled(
                format!(
                    "{} {}",
                    tr("预计可释放", "Est. savings"),
                    format_cache_estimate(
                        report.occupied_cache_bytes(),
                        report.cleanable_cache_bytes()
                    )
                ),
                Style::default()
                    .fg(Theme::GREEN)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::styled(
            tr(
                "无法预估的缓存单独清理，执行后显示占用变化。",
                "Caches without estimates are cleaned separately. Usage is measured after cleanup.",
            ),
            Style::default().fg(Theme::MUTED),
        ),
    ];
    f.render_widget(Paragraph::new(lines).block(block), area);
}

fn render_cache_list(f: &mut Frame, area: Rect, state: &mut AppState) {
    let block = Theme::surface(true);
    let inner = block.inner(area);
    f.render_widget(block, area);

    if state.report.is_none() {
        f.render_widget(Paragraph::new(tr("扫描中...", "Scanning...")), inner);
        return;
    };

    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(inner);

    let header_text = format!(
        "  {}{}{}{}{}",
        pad_right(tr("体积占比", "Share"), 12),
        pad_right(tr("实际占用", "On disk"), 12),
        pad_right(tr("预计可释放", "Est. savings"), 15),
        pad_right(tr("缓存名称", "Cache name"), 20),
        tr("清理方式", "Cleanup policy"),
    );
    f.render_widget(
        Paragraph::new(Line::styled(header_text, Style::default().fg(Theme::MUTED)))
            .style(Style::default().bg(Theme::BG_TABLE_HEAD)),
        sections[0],
    );

    let caches: Vec<_> = state.visible_caches().collect();
    if caches.is_empty() {
        f.render_widget(
            Paragraph::new(vec![
                Line::raw(""),
                Line::styled(
                    tr("没有匹配的开发缓存。", "No matching caches."),
                    Style::default().fg(Theme::GREEN),
                ),
            ]),
            sections[1],
        );
        return;
    }

    let max_bytes = caches
        .iter()
        .map(|c| c.size_bytes)
        .max()
        .unwrap_or(1)
        .max(1);
    let anim = state.bar_anim.clamp(0.1, 1.0);
    let cmd_budget = (sections[1].width as usize).saturating_sub(61).max(16);

    let items: Vec<ListItem> = caches
        .iter()
        .map(|c| {
            let scaled = ((c.size_bytes as f64) * anim).round() as u64;
            let mut spans = mini_bar(10, scaled, max_bytes, Theme::PURPLE);
            spans.push(Span::styled(
                format!("  {}", pad_right(&format_bytes(c.size_bytes), 12)),
                Theme::size_style(c.size_bytes),
            ));
            spans.push(Span::styled(
                pad_right(&c.estimate_label(), 15),
                Style::default().fg(if c.disk_bytes() > 0 {
                    Theme::GREEN
                } else {
                    Theme::MUTED
                }),
            ));
            spans.push(Span::styled(
                pad_right(
                    &truncate_middle(&state.scoped_name(c.dev_id, &c.name), 19),
                    20,
                ),
                Style::default()
                    .fg(Theme::TEXT)
                    .add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::styled(
                truncate_width(&c.clean_hint, cmd_budget),
                Style::default().fg(Theme::ACCENT),
            ));
            ListItem::new(Line::from(spans))
        })
        .collect();

    let mut list_state = ListState::default();
    list_state.select(Some(state.cache_cursor.min(caches.len() - 1)));

    let list = List::new(items)
        .highlight_style(Theme::row_selected())
        .highlight_symbol("▌ ");

    f.render_stateful_widget(list, sections[1], &mut list_state);
    state.hits.list_rect = Some(sections[1]);
    state.hits.list_offset = list_state.offset();
}

fn render_cache_detail(f: &mut Frame, area: Rect, state: &mut AppState) {
    let block = Theme::surface(false);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let Some(cache) = state.selected_cache().cloned() else {
        f.render_widget(
            Paragraph::new(Line::styled(
                tr("未选中缓存项", "No cache selected"),
                Style::default().fg(Theme::MUTED),
            )),
            inner,
        );
        return;
    };

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(2),
        ])
        .split(inner);

    let can_clean = cache.is_cleanable();
    let top_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
        .split(rows[0]);

    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                if can_clean {
                    tr(" 一键官方清理 ", " Official Prune ")
                } else {
                    tr(" 共享依赖 ", " Shared ")
                },
                Style::default()
                    .fg(Theme::BG_BASE)
                    .bg(if can_clean {
                        Theme::GREEN
                    } else {
                        Theme::MUTED
                    })
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("  "),
            Span::styled(
                cache.name.clone(),
                Style::default()
                    .fg(Theme::TEXT)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  {}", cache.estimate_label()),
                Style::default()
                    .fg(Theme::PURPLE)
                    .add_modifier(Modifier::BOLD),
            ),
        ])),
        top_cols[0],
    );

    let actions = [
        (
            DetailAction::CleanCache,
            tr(" [Enter] 直接清理 ", " [Enter] Clean now ").to_string(),
            Style::default()
                .fg(Theme::BG_BASE)
                .bg(Theme::GREEN)
                .add_modifier(Modifier::BOLD),
        ),
        (
            DetailAction::Reveal,
            tr(" [o] 访达定位 ", " [o] Reveal ").to_string(),
            Style::default()
                .fg(Theme::ACCENT)
                .bg(Theme::CHIP_BG)
                .add_modifier(Modifier::BOLD),
        ),
    ];
    render_action_pills(
        f,
        top_cols[1],
        if can_clean && !state.cache_cleaning {
            &actions[..]
        } else {
            &actions[1..]
        },
        &mut state.hits,
    );

    f.render_widget(
        Paragraph::new(Line::styled(
            "─".repeat(rows[1].width as usize),
            Style::default().fg(Theme::BORDER),
        )),
        rows[1],
    );

    let path_w = (rows[2].width as usize).saturating_sub(12).max(16);
    let details = vec![
        Line::from(vec![
            Span::styled(
                if can_clean {
                    tr("执行命令  ", "Command   ")
                } else {
                    tr("仅统计    ", "Info      ")
                },
                Style::default().fg(Theme::MUTED),
            ),
            Span::styled(
                cache.clean_hint.clone(),
                Style::default()
                    .fg(Theme::ACCENT)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                tr("缓存路径  ", "Location  "),
                Style::default().fg(Theme::MUTED),
            ),
            Span::styled(
                truncate_middle(&shorten_home(&cache.path), path_w),
                Style::default().fg(Theme::SUBTEXT),
            ),
            Span::styled(
                if is_zh() {
                    format!("  ({} 个文件)", cache.file_count)
                } else {
                    format!("  ({} files)", cache.file_count)
                },
                Style::default().fg(Theme::MUTED),
            ),
        ]),
    ];
    f.render_widget(Paragraph::new(details), rows[2]);
}
