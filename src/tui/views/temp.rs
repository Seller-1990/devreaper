use crate::config::home_dir;
use crate::domain::{TmpDisposition, format_age, format_bytes};
use crate::i18n::{is_zh, pad_right, tr};
use crate::tui::state::{AppState, DetailAction, TmpRow};
use crate::tui::theme::{
    Theme, mini_bar, pulse_accent, pulse_dot, pulse_green, section_divider, truncate_middle,
    truncate_width,
};
use crate::tui::views::{render_action_pills, render_scrollable_pane};
use chrono::Utc;
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph, Wrap};
use unicode_width::UnicodeWidthStr;

pub fn render(f: &mut Frame, area: Rect, state: &mut AppState) {
    let drawer_h = if state.drawer_collapsed {
        1
    } else if area.height >= 26 {
        10
    } else {
        8
    };
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .spacing(1)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(7),
            Constraint::Length(drawer_h),
        ])
        .split(area);

    render_toolbar(f, rows[0], state);
    render_full_tree(f, rows[1], state);
    render_bottom_drawer(f, rows[2], state);
}

fn render_toolbar(f: &mut Frame, area: Rect, state: &mut AppState) {
    let prot = state
        .report
        .as_ref()
        .map(|r| r.tmp_protected_count)
        .unwrap_or(0);
    let spans = if is_zh() {
        vec![
            Span::styled(
                format!(" 保留最新 {} 批 ", state.config.tmp.keep_latest_per_group),
                Style::default().fg(Theme::ACCENT).bg(Theme::CHIP_BG),
            ),
            Span::raw(" "),
            Span::styled(
                format!(" 冷却 {}m ", state.config.tmp.min_idle_minutes),
                Style::default().fg(Theme::BLUE).bg(Theme::CHIP_BG),
            ),
            Span::raw(" "),
            Span::styled(
                format!(" 超 {}h 过期 ", state.config.tmp.max_keep_age_hours),
                Style::default().fg(Theme::AMBER).bg(Theme::CHIP_BG),
            ),
            Span::raw(" "),
            Span::styled(
                format!(" 🛡 保护 {prot} 项 "),
                Style::default().fg(Theme::GREEN).bg(Theme::CHIP_BG),
            ),
        ]
    } else {
        vec![
            Span::styled(
                format!(" keep {} ", state.config.tmp.keep_latest_per_group),
                Style::default().fg(Theme::ACCENT).bg(Theme::CHIP_BG),
            ),
            Span::raw(" "),
            Span::styled(
                format!(" cool {}m ", state.config.tmp.min_idle_minutes),
                Style::default().fg(Theme::BLUE).bg(Theme::CHIP_BG),
            ),
            Span::raw(" "),
            Span::styled(
                format!(" >{}h exp ", state.config.tmp.max_keep_age_hours),
                Style::default().fg(Theme::AMBER).bg(Theme::CHIP_BG),
            ),
            Span::raw(" "),
            Span::styled(
                format!(" 🛡 {prot} prot "),
                Style::default().fg(Theme::GREEN).bg(Theme::CHIP_BG),
            ),
        ]
    };

    let left_w: u16 = spans
        .iter()
        .map(|s| UnicodeWidthStr::width(s.content.as_ref()) as u16)
        .sum();
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(left_w.min(area.width)),
            Constraint::Min(0),
        ])
        .split(area);

    f.render_widget(Paragraph::new(Line::from(spans)), cols[0]);

    if cols[1].width >= 12 {
        let search_line = if state.search_active || !state.search_query.is_empty() {
            let mut s = vec![Span::styled(
                format!(" ⌕ {} ", state.search_query),
                Style::default()
                    .fg(Theme::TEXT)
                    .bg(Theme::ROW_BG)
                    .add_modifier(Modifier::BOLD),
            )];
            if state.search_active {
                s.push(Span::styled(
                    "▌ ",
                    Style::default()
                        .fg(pulse_accent(state.ui_tick))
                        .bg(Theme::ROW_BG),
                ));
            }
            state.hits.search_rect = Some(cols[1]);
            Line::from(s)
        } else {
            let pill = tr(" ⌕ [/] 搜索临时盘... ", " ⌕ [/] Search... ");
            let pw = UnicodeWidthStr::width(pill) as u16;
            let px = cols[1].x + cols[1].width.saturating_sub(pw);
            state.hits.search_rect = Some(Rect::new(px, cols[1].y, pw.min(cols[1].width), 1));
            Line::from(vec![Span::styled(
                pill,
                Style::default().fg(Theme::MUTED).bg(Theme::CHIP_BG),
            )])
        };
        f.render_widget(
            Paragraph::new(search_line).alignment(Alignment::Right),
            cols[1],
        );
    }
}

fn render_full_tree(f: &mut Frame, area: Rect, state: &mut AppState) {
    let block = Theme::surface(true);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let Some(report) = &state.report else {
        f.render_widget(Paragraph::new(tr("扫描中...", "Scanning...")), inner);
        return;
    };

    let visible = state.visible_tmp_rows();
    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(inner);

    let wide = sections[1].width >= 82;
    let header_text = if wide {
        if is_zh() {
            format!(
                "        {}{}     体积  {}{}{}目录源",
                pad_right("任务分组 / 批次", 22),
                pad_right("占比", 9),
                pad_right("批数", 7),
                pad_right("安全可回收", 15),
                pad_right("最近写入", 10),
            )
        } else {
            format!(
                "        {}{}     Size  {}{}{}Root",
                pad_right("Group / Run", 22),
                pad_right("Bar", 9),
                pad_right("Runs", 7),
                pad_right("Freeable", 15),
                pad_right("Updated", 10),
            )
        }
    } else if is_zh() {
        format!(
            "        {}{}     体积  {}可回收",
            pad_right("任务分组 / 批次", 18),
            pad_right("占比", 6),
            pad_right("批数", 7),
        )
    } else {
        format!(
            "        {}{}     Size  {}Freeable",
            pad_right("Group / Run", 18),
            pad_right("Bar", 6),
            pad_right("Runs", 7),
        )
    };
    f.render_widget(
        Paragraph::new(Line::styled(header_text, Style::default().fg(Theme::MUTED)))
            .style(Style::default().bg(Theme::BG_TABLE_HEAD)),
        sections[0],
    );

    if visible.is_empty() {
        f.render_widget(
            Paragraph::new(vec![
                Line::raw(""),
                Line::styled(
                    tr("没有匹配的临时目录。", "No matching temp groups."),
                    Style::default().fg(Theme::GREEN),
                ),
            ]),
            sections[1],
        );
        return;
    }

    state.hits.list_rect = Some(sections[1]);

    let max_group_bytes = report
        .tmp_groups
        .iter()
        .map(|g| g.total_bytes)
        .max()
        .unwrap_or(1)
        .max(1);
    let entry_name_w = (sections[1].width as usize).saturating_sub(38).max(18);
    let now = Utc::now();

    let items: Vec<ListItem> = visible
        .iter()
        .map(|row| match *row {
            TmpRow::Group(gi) => {
                let g = &report.tmp_groups[gi];
                let expanded = state.expanded_tmp_groups.contains(&gi);
                let arrow = if expanded { "▾ " } else { "▸ " };
                let selected_in_group = g
                    .entries
                    .iter()
                    .filter(|e| state.selected_tmp_ids.contains(&e.id))
                    .count();
                let check = if selected_in_group > 0
                    && selected_in_group >= g.reclaimable_count
                    && g.reclaimable_count > 0
                {
                    Span::styled(
                        "[x] ",
                        Style::default()
                            .fg(Theme::AMBER)
                            .add_modifier(Modifier::BOLD),
                    )
                } else if selected_in_group > 0 {
                    Span::styled("[-] ", Style::default().fg(Theme::AMBER))
                } else {
                    Span::styled("[ ] ", Style::default().fg(Theme::MUTED))
                };

                let bar_color = if g.total_bytes >= 1024 * 1024 * 1024 {
                    Theme::RED
                } else if g.total_bytes >= 100 * 1024 * 1024 {
                    Theme::AMBER
                } else {
                    Theme::BLUE
                };
                let (key_w, bar_w) = if wide { (21, 8) } else { (17, 5) };
                let mut spans = vec![
                    check,
                    Span::styled(arrow, Style::default().fg(Theme::ACCENT)),
                    Span::styled(
                        format!(
                            "{} ",
                            pad_right(
                                &truncate_middle(&state.scoped_name(g.dev_id, &g.group_key), key_w),
                                key_w
                            )
                        ),
                        Style::default()
                            .fg(Theme::TEXT)
                            .add_modifier(Modifier::BOLD),
                    ),
                ];
                spans.extend(mini_bar(bar_w, g.total_bytes, max_group_bytes, bar_color));
                spans.push(Span::styled(
                    format!(" {:>9}  ", format_bytes(g.total_bytes)),
                    Theme::size_style(g.total_bytes),
                ));
                spans.push(Span::styled(
                    if is_zh() {
                        format!("{:>3}项  ", g.item_count)
                    } else {
                        format!("{:>4}x  ", g.item_count)
                    },
                    Style::default().fg(Theme::MUTED),
                ));
                let free_str = format!("{} {}", tr("可收", "free"), format_bytes(g.reclaimable_bytes));
                spans.push(Span::styled(
                    if wide {
                        pad_right(&free_str, 15)
                    } else {
                        free_str
                    },
                    Style::default().fg(if g.reclaimable_bytes > 0 {
                        Theme::GREEN
                    } else {
                        Theme::MUTED
                    }),
                ));
                if wide {
                    let age = format_age(g.latest_modified_at, now);
                    spans.push(Span::styled(
                        format!("{} ", pad_right(&truncate_width(&age, 9), 9)),
                        Style::default().fg(Theme::MUTED),
                    ));
                    spans.push(Span::styled(
                        g.root.label(),
                        Style::default().fg(Theme::BLUE),
                    ));
                }

                ListItem::new(Line::from(spans))
            }
            TmpRow::Entry(gi, ei) => {
                let e = &report.tmp_groups[gi].entries[ei];
                let check = if !e.disposition.is_deletable_manually() {
                    Span::styled(
                        tr("    锁 ", "   [L] "),
                        Style::default()
                            .fg(Theme::GREEN)
                            .add_modifier(Modifier::BOLD),
                    )
                } else if state.selected_tmp_ids.contains(&e.id) {
                    Span::styled(
                        "   [x] ",
                        Style::default()
                            .fg(Theme::AMBER)
                            .add_modifier(Modifier::BOLD),
                    )
                } else {
                    Span::styled("   [ ] ", Style::default().fg(Theme::MUTED))
                };
                let disp_span = if e.disposition == TmpDisposition::LockedByProcess {
                    let badge = format!("{} {}", pulse_dot(state.ui_tick), tr("占用", "Busy"));
                    Span::styled(
                        format!("{} ", pad_right(&badge, 7)),
                        Style::default()
                            .fg(pulse_green(state.ui_tick))
                            .add_modifier(Modifier::BOLD),
                    )
                } else {
                    Span::styled(
                        format!("{} ", pad_right(e.disposition.badge(), 7)),
                        Theme::tmp_disp_style(e.disposition),
                    )
                };
                ListItem::new(Line::from(vec![
                    check,
                    disp_span,
                    Span::styled(
                        format!("{:>9}  ", format_bytes(e.size_bytes)),
                        Theme::size_style(e.size_bytes),
                    ),
                    Span::styled(
                        format!(
                            "{}  ",
                            pad_right(&truncate_width(&e.name, entry_name_w), entry_name_w)
                        ),
                        Style::default().fg(Theme::TEXT),
                    ),
                    Span::styled(
                        format_age(e.modified_at, now),
                        Style::default().fg(Theme::MUTED),
                    ),
                ]))
            }
        })
        .collect();

    let mut list_state = ListState::default();
    list_state.select(Some(state.tmp_cursor));

    let list = List::new(items)
        .highlight_style(Theme::row_selected())
        .highlight_symbol("▌ ");

    f.render_stateful_widget(list, sections[1], &mut list_state);
    state.hits.list_offset = list_state.offset();
}

fn render_bottom_drawer(f: &mut Frame, area: Rect, state: &mut AppState) {
    let block = Theme::surface(false);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let Some(report) = state.report.as_ref() else {
        state.hits.detail_rect = Some(inner);
        state.detail_max_scroll = 0;
        f.render_widget(Paragraph::new(tr("等待扫描...", "Waiting for scan...")), inner);
        return;
    };

    let visible = state.visible_tmp_rows();
    let Some(&row) = visible.get(state.tmp_cursor) else {
        state.hits.detail_rect = Some(inner);
        state.detail_max_scroll = 0;
        f.render_widget(Paragraph::new(tr("未选中任何项目", "No item selected")), inner);
        return;
    };

    let drawer_rows = if state.drawer_collapsed || inner.height <= 2 {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1)])
            .split(inner)
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Min(2),
            ])
            .split(inner)
    };

    let top_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(42), Constraint::Percentage(58)])
        .split(drawer_rows[0]);

    let body_cols = if drawer_rows.len() >= 3 {
        f.render_widget(
            Paragraph::new(Line::styled(
                "─".repeat(drawer_rows[1].width as usize),
                Style::default().fg(Theme::BORDER),
            )),
            drawer_rows[1],
        );
        Some(
            Layout::default()
                .direction(Direction::Horizontal)
                .spacing(2)
                .constraints([Constraint::Percentage(46), Constraint::Percentage(54)])
                .split(drawer_rows[2]),
        )
    } else {
        state.hits.detail_rect = Some(inner);
        state.detail_max_scroll = 0;
        None
    };

    let pill_chip = |fg| {
        Style::default()
            .fg(fg)
            .bg(Theme::CHIP_BG)
            .add_modifier(Modifier::BOLD)
    };
    let pill_solid = |bg| {
        Style::default()
            .fg(Theme::BG_BASE)
            .bg(bg)
            .add_modifier(Modifier::BOLD)
    };
    let fold_pill = (
        DetailAction::ToggleDrawer,
        if state.drawer_collapsed {
            tr(" [v] 展开 ", " [v] Open ").to_string()
        } else {
            tr(" [v] 收起 ", " [v] Fold ").to_string()
        },
        pill_chip(Theme::SUBTEXT),
    );
    let now = Utc::now();

    match row {
        TmpRow::Group(gi) => {
            let g = &report.tmp_groups[gi];
            let expanded = state.expanded_tmp_groups.contains(&gi);
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(format!(" {} ", g.root.label()), pill_chip(Theme::BLUE)),
                    Span::raw(" "),
                    Span::styled(
                        g.group_key.clone(),
                        Style::default()
                            .fg(Theme::TEXT)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!("  {}", format_bytes(g.total_bytes)),
                        Theme::size_style(g.total_bytes),
                    ),
                ])),
                top_cols[0],
            );

            let mut actions = vec![(
                DetailAction::ToggleExpand,
                if expanded {
                    tr(" [Enter] 收起 ", " [Enter] Fold ").to_string()
                } else {
                    tr(" [Enter] 展开 ", " [Enter] Open ").to_string()
                },
                pill_chip(Theme::ACCENT),
            )];
            if g.reclaimable_count > 0 {
                actions.push((
                    DetailAction::ToggleSelect,
                    tr(" [Space] 勾选 ", " [Space] Pick ").to_string(),
                    pill_chip(Theme::AMBER),
                ));
                actions.push((
                    DetailAction::OpenClean,
                    super::preview_label(state),
                    pill_solid(Theme::GREEN),
                ));
            }
            actions.push((
                DetailAction::ToggleWhitelist,
                tr(" [i] 白名单 ", " [i] Protect ").to_string(),
                pill_chip(Theme::BLUE),
            ));
            actions.push(fold_pill);
            render_action_pills(f, top_cols[1], &actions, &mut state.hits);

            let Some(body_cols) = body_cols else {
                return;
            };

            let keep_count = g
                .entries
                .iter()
                .filter(|e| {
                    matches!(
                        e.disposition,
                        TmpDisposition::KeepLatest | TmpDisposition::CoolingDown
                    )
                })
                .count();
            let pct = if g.total_bytes > 0 {
                (g.reclaimable_bytes as f64 / g.total_bytes as f64) * 100.0
            } else {
                0.0
            };
            let mut ratio_spans = vec![Span::styled(
                tr("可收占比  ", "Freeable  "),
                Style::default().fg(Theme::MUTED),
            )];
            ratio_spans.extend(mini_bar(
                14,
                g.reclaimable_bytes,
                g.total_bytes.max(1),
                Theme::GREEN,
            ));
            ratio_spans.push(Span::styled(
                format!(" {:.0}% ({})", pct, format_bytes(g.reclaimable_bytes)),
                Style::default()
                    .fg(Theme::GREEN)
                    .add_modifier(Modifier::BOLD),
            ));

            let left_lines = vec![
                Line::from(ratio_spans),
                Line::from(vec![
                    Span::styled(tr("批次分布  ", "Summary   "), Style::default().fg(Theme::MUTED)),
                    Span::styled(
                        format!("✓ {} {}  ", tr("可收", "Free"), g.reclaimable_count),
                        Style::default().fg(Theme::GREEN),
                    ),
                    Span::styled(
                        format!("★ {} {}  ", tr("保留", "Keep"), keep_count),
                        Style::default().fg(Theme::BLUE),
                    ),
                    Span::styled(
                        format!("🔒 {} {}", tr("占用", "Busy"), g.locked_count),
                        Style::default().fg(Theme::AMBER),
                    ),
                ]),
                Line::from(vec![
                    Span::styled(tr("最新写入  ", "Updated   "), Style::default().fg(Theme::MUTED)),
                    Span::styled(
                        format_age(g.latest_modified_at, now),
                        Style::default().fg(Theme::TEXT),
                    ),
                    Span::styled(
                        if is_zh() {
                            format!("  · 共 {} 个批次", g.item_count)
                        } else {
                            format!("  · {} runs total", g.item_count)
                        },
                        Style::default().fg(Theme::MUTED),
                    ),
                ]),
            ];
            f.render_widget(Paragraph::new(left_lines), body_cols[0]);

            // 右半：组内体积 Top 5 子批次预览（免展开直接看清大户）
            let mut right_lines = vec![section_divider(
                tr("组内大户预览 (Top 5) · 滚轮/[ ] 翻页", "Largest Runs (Top 5) · wheel/[ ]"),
                Theme::ACCENT,
            )];
            let mut top_entries: Vec<_> = g.entries.iter().collect();
            top_entries.sort_by_key(|item| std::cmp::Reverse(item.size_bytes));
            let max_sub = top_entries
                .first()
                .map(|e| e.size_bytes)
                .unwrap_or(1)
                .max(1);
            let name_w = (body_cols[1].width as usize).saturating_sub(31).max(10);
            for e in top_entries.into_iter().take(5) {
                let (icon, col) = match e.disposition {
                    TmpDisposition::Reclaimable => ("✕", Theme::RED),
                    TmpDisposition::LockedByProcess => (pulse_dot(state.ui_tick), Theme::GREEN),
                    TmpDisposition::KeepLatest => ("★", Theme::BLUE),
                    TmpDisposition::CoolingDown => ("◔", Theme::AMBER),
                    TmpDisposition::ProtectedSystem => ("◆", Theme::MUTED),
                };
                let mut s = vec![Span::styled(
                    format!(" {icon} "),
                    Style::default().fg(col).add_modifier(Modifier::BOLD),
                )];
                s.extend(mini_bar(5, e.size_bytes, max_sub, col));
                s.push(Span::styled(
                    format!(" {:>8}  ", format_bytes(e.size_bytes)),
                    Theme::size_style(e.size_bytes),
                ));
                s.push(Span::styled(
                    pad_right(&truncate_width(&e.name, name_w), name_w),
                    Style::default().fg(Theme::TEXT),
                ));
                s.push(Span::styled(
                    format!(" {}", format_age(e.modified_at, now)),
                    Style::default().fg(Theme::MUTED),
                ));
                right_lines.push(Line::from(s));
            }
            render_scrollable_pane(f, body_cols[1], right_lines, state);
        }
        TmpRow::Entry(gi, ei) => {
            let e = &report.tmp_groups[gi].entries[ei];
            let selected = state.selected_tmp_ids.contains(&e.id);
            let disp_bg = match e.disposition {
                TmpDisposition::LockedByProcess => Theme::GREEN,
                TmpDisposition::KeepLatest => Theme::BLUE,
                TmpDisposition::CoolingDown => Theme::AMBER,
                TmpDisposition::Reclaimable => Theme::RED,
                TmpDisposition::ProtectedSystem => Theme::MUTED,
            };
            let title_w = (top_cols[0].width as usize).saturating_sub(14).max(10);
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(format!(" {} ", e.disposition.badge()), pill_solid(disp_bg)),
                    Span::raw(" "),
                    Span::styled(
                        truncate_width(&e.name, title_w),
                        Style::default()
                            .fg(Theme::TEXT)
                            .add_modifier(Modifier::BOLD),
                    ),
                ])),
                top_cols[0],
            );

            let mut actions = Vec::new();
            if e.disposition.is_deletable_manually() {
                actions.push((
                    DetailAction::ToggleSelect,
                    if selected {
                        tr(" [✓] 已选 ", " [✓] Picked ").to_string()
                    } else {
                        tr(" [Space] 勾选 ", " [Space] Pick ").to_string()
                    },
                    if selected {
                        pill_solid(Theme::AMBER)
                    } else {
                        pill_chip(Theme::AMBER)
                    },
                ));
                actions.push((
                    DetailAction::OpenClean,
                    super::preview_label(state),
                    pill_solid(Theme::GREEN),
                ));
            }
            if !e.active_procs.is_empty() {
                let any_paused = e.active_procs.iter().any(|p| p.paused);
                actions.push((
                    DetailAction::ToggleFreeze,
                    if any_paused {
                        tr(" [z] 恢复 ", " [z] Resume ").to_string()
                    } else {
                        tr(" [z] 冻结 ", " [z] Freeze ").to_string()
                    },
                    pill_chip(Theme::AMBER),
                ));
            }
            actions.push((
                DetailAction::Reveal,
                tr(" [o] 定位 ", " [o] Reveal ").to_string(),
                pill_chip(Theme::ACCENT),
            ));
            actions.push((
                DetailAction::ToggleWhitelist,
                tr(" [i] 白名单 ", " [i] Protect ").to_string(),
                pill_chip(Theme::BLUE),
            ));
            actions.push(fold_pill);
            render_action_pills(f, top_cols[1], &actions, &mut state.hits);

            let Some(body_cols) = body_cols else {
                return;
            };

            let left_lines = vec![
                Line::from(vec![
                    Span::styled(tr("体积 ", "Size "), Style::default().fg(Theme::MUTED)),
                    Span::styled(format_bytes(e.size_bytes), Theme::size_style(e.size_bytes)),
                    Span::styled(
                        if is_zh() {
                            format!(" · {} 个文件 · {}", e.file_count, format_age(e.modified_at, now))
                        } else {
                            format!(" · {} files · {}", e.file_count, format_age(e.modified_at, now))
                        },
                        Style::default().fg(Theme::MUTED),
                    ),
                ]),
                Line::from(vec![
                    Span::styled(tr("判定 ", "Why  "), Style::default().fg(Theme::MUTED)),
                    Span::styled(e.reason.clone(), Style::default().fg(Theme::TEXT)),
                ]),
                Line::from(vec![
                    Span::styled(tr("路径 ", "Path "), Style::default().fg(Theme::MUTED)),
                    Span::styled(
                        truncate_middle(
                            &e.path.display().to_string(),
                            body_cols[0].width.saturating_sub(6) as usize,
                        ),
                        Style::default().fg(Theme::SUBTEXT),
                    ),
                ]),
            ];
            f.render_widget(
                Paragraph::new(left_lines).wrap(Wrap { trim: false }),
                body_cols[0],
            );

            let mut right_lines = Vec::new();
            if e.active_procs.is_empty() {
                right_lines.push(section_divider(
                    tr("占用进程", "Holding Processes"),
                    Theme::MUTED,
                ));
                right_lines.push(Line::raw(""));
                right_lines.push(Line::styled(
                    tr("  ✓ 无运行中进程打开此临时目录。", "  ✓ No running process holds this directory."),
                    Style::default().fg(Theme::SUBTEXT),
                ));
            } else {
                right_lines.push(section_divider(
                    tr("占用进程 · 点击 [z] 冻结/恢复", "Holding Processes · [z] freeze"),
                    Theme::GREEN,
                ));
                let home_str = home_dir().to_string_lossy().into_owned();
                let mut procs = e.active_procs.clone();
                procs.sort_by_key(|item| std::cmp::Reverse(item.rss_bytes));
                let max_rss = procs.first().map(|p| p.rss_bytes).unwrap_or(1).max(1);
                for p in &procs {
                    let ram_col = if p.rss_bytes >= 1024 * 1024 * 1024 {
                        Theme::RED
                    } else if p.rss_bytes >= 100 * 1024 * 1024 {
                        Theme::AMBER
                    } else {
                        Theme::GREEN
                    };
                    let mut p_spans = vec![
                        Span::styled(format!(" PID {:<6} ", p.pid), Style::default().fg(Theme::SUBTEXT)),
                        Span::styled(
                            format!("{:<9} ", truncate_width(&p.name, 9)),
                            Style::default()
                                .fg(Theme::TEXT)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            format!("{:>8} ", format_bytes(p.rss_bytes)),
                            Style::default().fg(ram_col).add_modifier(Modifier::BOLD),
                        ),
                    ];
                    p_spans.extend(mini_bar(7, p.rss_bytes, max_rss, ram_col));
                    if p.paused {
                        p_spans.push(Span::styled(
                            tr(" [冻]", " [P]"),
                            Style::default()
                                .fg(Theme::AMBER)
                                .add_modifier(Modifier::BOLD),
                        ));
                    }
                    right_lines.push(Line::from(p_spans));
                    let compact_cmd = if home_str.len() > 1 {
                        p.cmd.replace(&home_str, "~")
                    } else {
                        p.cmd.clone()
                    };
                    let short_cmd: String = compact_cmd.chars().take(220).collect();
                    right_lines.push(Line::from(vec![
                        Span::styled("  └─", Style::default().fg(Theme::BORDER)),
                        Span::styled(short_cmd, Style::default().fg(Theme::MUTED)),
                    ]));
                }
            }
            render_scrollable_pane(f, body_cols[1], right_lines, state);
        }
    }
}
