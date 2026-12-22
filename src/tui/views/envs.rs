use crate::config::{home_dir, shorten_home};
use crate::domain::{EnvStatus, format_age, format_bytes};
use crate::i18n::{is_zh, pad_right, tr};
use crate::tui::state::{AppState, DetailAction, EnvFilter, EnvListRow};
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
    render_full_table(f, rows[1], state);
    render_bottom_drawer(f, rows[2], state);
}

fn filter_count(state: &AppState, flt: EnvFilter) -> Option<usize> {
    let report = state.report.as_ref()?;
    let n = match flt {
        EnvFilter::All => report.envs.len() + report.runtimes.len(),
        EnvFilter::Cleanable => report.envs.iter().filter(|e| e.status.is_cleanable_by_default()).count(),
        EnvFilter::Running => report.running_env_count(),
        EnvFilter::Active => report
            .envs
            .iter()
            .filter(|e| e.status == EnvStatus::Active)
            .count(),
        EnvFilter::Official => report.runtimes.len(),
    };
    Some(n)
}

fn render_toolbar(f: &mut Frame, area: Rect, state: &mut AppState) {
    let mut x = area.x;
    let mut spans = Vec::new();

    for flt in EnvFilter::ALL {
        let label = if let Some(n) = filter_count(state, flt) {
            format!(" {} {} ", flt.label(), n)
        } else {
            format!(" {} ", flt.label())
        };
        let w = UnicodeWidthStr::width(label.as_str()) as u16;
        state
            .hits
            .env_filter_rects
            .push((flt, Rect::new(x, area.y, w, 1)));
        x = x.saturating_add(w).saturating_add(1);

        if flt == state.env_filter {
            let bg = match flt {
                EnvFilter::Official | EnvFilter::Running => Theme::GREEN,
                EnvFilter::Cleanable => Theme::AMBER,
                EnvFilter::All | EnvFilter::Active => Theme::ACCENT,
            };
            spans.push(Span::styled(
                label,
                Style::default()
                    .fg(Theme::BG_BASE)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ));
        } else {
            spans.push(Span::styled(
                label,
                Style::default().fg(Theme::SUBTEXT).bg(Theme::CHIP_BG),
            ));
        }
        spans.push(Span::raw(" "));
    }

    let left_used = x.saturating_sub(area.x);
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(left_used.min(area.width)),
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
            let pill = tr(" ⌕ [/] 搜索环境... ", " ⌕ [/] Search... ");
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

/// 100% 全宽无框表格：自带比例微柱状图 + 活跃时间 + 完整项目路径（绝不轻易截断）
fn render_full_table(f: &mut Frame, area: Rect, state: &mut AppState) {
    let block = Theme::surface(true);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let Some(report) = &state.report else {
        f.render_widget(Paragraph::new(tr("扫描中...", "Scanning...")), inner);
        return;
    };

    let rows = state.visible_env_rows();
    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(inner);

    let wide = sections[1].width >= 82;
    let header_text = if wide {
        if is_zh() {
            format!(
                "      {}{}     体积  {}{}项目与环境路径",
                pad_right("状态", 8),
                pad_right("类型", 7),
                pad_right("占比", 7),
                pad_right("活跃", 9),
            )
        } else {
            format!(
                "      {}{}     Size  {}{}Project & Environment",
                pad_right("Status", 8),
                pad_right("Type", 7),
                pad_right("Bar", 7),
                pad_right("Active", 9),
            )
        }
    } else if is_zh() {
        format!(
            "      {}{}     体积  项目与环境路径",
            pad_right("状态", 8),
            pad_right("类型", 7),
        )
    } else {
        format!(
            "      {}{}     Size  Project & Environment",
            pad_right("Status", 8),
            pad_right("Type", 7),
        )
    };
    f.render_widget(
        Paragraph::new(Line::styled(header_text, Style::default().fg(Theme::MUTED)))
            .style(Style::default().bg(Theme::BG_TABLE_HEAD)),
        sections[0],
    );

    if rows.is_empty() {
        f.render_widget(
            Paragraph::new(vec![
                Line::raw(""),
                Line::styled(
                    tr("当前筛选条件下没有匹配的环境。", "No environments match the current filter."),
                    Style::default().fg(Theme::SUBTEXT),
                ),
            ]),
            sections[1],
        );
        return;
    }

    state.hits.list_rect = Some(sections[1]);

    let max_bytes = report
        .envs
        .iter()
        .map(|e| e.size_bytes)
        .chain(report.runtimes.iter().map(|r| r.size_bytes))
        .max()
        .unwrap_or(1)
        .max(1);
    let prefix_w = if wide { 48 } else { 32 };
    let name_budget = (sections[1].width as usize).saturating_sub(prefix_w + 1).max(16);
    let now = Utc::now();

    let items: Vec<ListItem> = rows
        .iter()
        .map(|row| match *row {
            EnvListRow::Env(idx) => {
                let env = &report.envs[idx];
                let check = if env.is_locked() {
                    Span::styled(
                        tr(" 锁 ", "[L] "),
                        Style::default()
                            .fg(Theme::GREEN)
                            .add_modifier(Modifier::BOLD),
                    )
                } else if state.selected_env_ids.contains(&env.id) {
                    Span::styled(
                        "[x] ",
                        Style::default()
                            .fg(Theme::AMBER)
                            .add_modifier(Modifier::BOLD),
                    )
                } else {
                    Span::styled("[ ] ", Style::default().fg(Theme::MUTED))
                };

                let status_span = if env.status == EnvStatus::Running {
                    let badge = format!("{} {}", pulse_dot(state.ui_tick), tr("运行", "Run"));
                    Span::styled(
                        format!("{} ", pad_right(&badge, 7)),
                        Style::default()
                            .fg(pulse_green(state.ui_tick))
                            .add_modifier(Modifier::BOLD),
                    )
                } else {
                    Span::styled(
                        format!("{} ", pad_right(env.status.badge(), 7)),
                        Theme::env_status_style(env.status),
                    )
                };

                let mut spans = vec![
                    check,
                    status_span,
                    Span::styled(
                        format!("{:<6} ", env.kind.short_label()),
                        Style::default().fg(Theme::SUBTEXT),
                    ),
                    Span::styled(
                        format!("{:>9}  ", format_bytes(env.size_bytes)),
                        Theme::size_style(env.size_bytes),
                    ),
                ];
                if wide {
                    let bar_col = match env.status {
                        EnvStatus::Running => Theme::GREEN,
                        EnvStatus::Active | EnvStatus::ReadOnly => Theme::BLUE,
                        EnvStatus::Stale | EnvStatus::Rebuildable => Theme::AMBER,
                        EnvStatus::OrphanOrBroken => Theme::RED,
                    };
                    spans.extend(mini_bar(6, env.size_bytes, max_bytes, bar_col));
                    spans.push(Span::raw(" "));
                    let age = format_age(env.last_active_at, now);
                    spans.push(Span::styled(
                        format!("{} ", pad_right(&truncate_width(&age, 8), 8)),
                        Style::default().fg(Theme::MUTED),
                    ));
                }
                spans.push(Span::styled(
                    truncate_middle(&state.scoped_name(env.dev_id, &env.name), name_budget),
                    Style::default().fg(Theme::TEXT),
                ));
                ListItem::new(Line::from(spans))
            }
            EnvListRow::Runtime(ri) => {
                let rt = &report.runtimes[ri];
                let sz = if rt.size_bytes > 0 {
                    format_bytes(rt.size_bytes)
                } else {
                    tr("系统内置", "sys/bin").to_string()
                };
                let dep = if !rt.used_by_envs.is_empty() {
                    if is_zh() {
                        format!(" ({}项目用)", rt.used_by_envs.len())
                    } else {
                        format!(" ({} used)", rt.used_by_envs.len())
                    }
                } else {
                    String::new()
                };
                let mut spans = vec![
                    Span::styled(
                        tr(" 护 ", "[P] "),
                        Style::default()
                            .fg(Theme::ACCENT)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!("{} ", pad_right(tr("◆ 正式", "◆ Base"), 7)),
                        Style::default()
                            .fg(Theme::ACCENT)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!("{:<6} ", rt.category.short_label()),
                        Style::default().fg(Theme::SUBTEXT),
                    ),
                    Span::styled(format!("{:>9}  ", sz), Style::default().fg(Theme::SUBTEXT)),
                ];
                if wide {
                    spans.extend(mini_bar(6, rt.size_bytes, max_bytes, Theme::ACCENT));
                    spans.push(Span::raw(" "));
                    spans.push(Span::styled(
                        format!("{} ", pad_right(tr("受保护", "Base"), 8)),
                        Style::default().fg(Theme::ACCENT),
                    ));
                }
                let rt_name_budget = name_budget.saturating_sub(UnicodeWidthStr::width(dep.as_str()));
                spans.push(Span::styled(
                    truncate_middle(
                        &state.scoped_name(rt.dev_id, &rt.name),
                        rt_name_budget.max(12),
                    ),
                    Style::default().fg(Theme::TEXT),
                ));
                spans.push(Span::styled(dep, Style::default().fg(Theme::GREEN)));
                ListItem::new(Line::from(spans))
            }
        })
        .collect();

    let mut list_state = ListState::default();
    list_state.select(Some(state.env_cursor));

    let list = List::new(items)
        .highlight_style(Theme::row_selected())
        .highlight_symbol("▌ ");

    f.render_stateful_widget(list, sections[1], &mut list_state);
    state.hits.list_offset = list_state.offset();
}

/// 底部横向双栏检查器抽屉：左放元信息+判定依据，右放可滚进程内存分布图，顶部固定一键按钮
fn render_bottom_drawer(f: &mut Frame, area: Rect, state: &mut AppState) {
    let block = Theme::surface(false);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let Some(report) = state.report.as_ref() else {
        state.hits.detail_rect = Some(inner);
        state.detail_max_scroll = 0;
        f.render_widget(
            Paragraph::new(tr("等待扫描结果...", "Waiting for scan...")),
            inner,
        );
        return;
    };

    let rows = state.visible_env_rows();
    let Some(&row) = rows.get(state.env_cursor) else {
        state.hits.detail_rect = Some(inner);
        state.detail_max_scroll = 0;
        f.render_widget(
            Paragraph::new(tr("未选中任何环境", "No environment selected")),
            inner,
        );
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
                Constraint::Length(1), // 抬头 + 右对齐快捷操作胶囊
                Constraint::Length(1), // 细分隔线
                Constraint::Min(2),    // 左右双栏详情体
            ])
            .split(inner)
    };

    let top_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(44), Constraint::Percentage(56)])
        .split(drawer_rows[0]);

    let expanded = drawer_rows.len() >= 3;
    let body_cols = if expanded {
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
                .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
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

    match row {
        EnvListRow::Runtime(ri) => {
            let rt = &report.runtimes[ri];
            let title_w = (top_cols[0].width as usize).saturating_sub(14).max(10);
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(tr(" ◆ 正式保护 ", " ◆ Official "), pill_solid(Theme::ACCENT)),
                    Span::raw(" "),
                    Span::styled(
                        truncate_width(&rt.name, title_w),
                        Style::default()
                            .fg(Theme::TEXT)
                            .add_modifier(Modifier::BOLD),
                    ),
                ])),
                top_cols[0],
            );
            let actions = vec![
                (
                    DetailAction::Reveal,
                    tr(" [o] 定位 ", " [o] Reveal ").to_string(),
                    pill_chip(Theme::ACCENT),
                ),
                fold_pill,
            ];
            render_action_pills(f, top_cols[1], &actions, &mut state.hits);

            let Some(body_cols) = body_cols else {
                return;
            };

            let left_lines = vec![
                Line::from(vec![
                    Span::styled(tr("管理器 ", "Mgr  "), Style::default().fg(Theme::MUTED)),
                    Span::styled(
                        format!("{}  {}", rt.manager, rt.version),
                        Style::default().fg(Theme::BLUE),
                    ),
                ]),
                Line::from(vec![
                    Span::styled(tr("路径   ", "Path "), Style::default().fg(Theme::MUTED)),
                    Span::styled(
                        truncate_middle(&shorten_home(&rt.path), body_cols[0].width.saturating_sub(8) as usize),
                        Style::default().fg(Theme::SUBTEXT),
                    ),
                ]),
                Line::raw(""),
                section_divider(tr("保护说明", "Protection Note"), Theme::GREEN),
                Line::from(vec![
                    Span::styled("  ", Style::default()),
                    Span::styled(rt.note.clone(), Style::default().fg(Theme::TEXT)),
                ]),
            ];
            f.render_widget(
                Paragraph::new(left_lines).wrap(Wrap { trim: false }),
                body_cols[0],
            );

            let mut right_lines = vec![section_divider(
                if is_zh() {
                    format!("依赖此正式环境的项目 ({} 个)", rt.used_by_envs.len())
                } else {
                    format!("Dependent Venvs ({})", rt.used_by_envs.len())
                },
                Theme::ACCENT,
            )];
            if rt.used_by_envs.is_empty() {
                right_lines.push(Line::styled(
                    tr(
                        "  暂未检测到直接绑定该路径的虚拟环境，仍属系统基础工具链予以保留。",
                        "  No project venv directly points here yet; kept as official base runtime.",
                    ),
                    Style::default().fg(Theme::MUTED),
                ));
            } else {
                for dep in &rt.used_by_envs {
                    right_lines.push(Line::from(vec![
                        Span::styled("  → ", Style::default().fg(Theme::GREEN)),
                        Span::styled(dep.clone(), Style::default().fg(Theme::TEXT)),
                    ]));
                }
            }
            render_scrollable_pane(f, body_cols[1], right_lines, state);
        }
        EnvListRow::Env(idx) => {
            let env = &report.envs[idx];
            let selected = state.selected_env_ids.contains(&env.id);
            let is_protected = state.config.is_protected_env(&env.path);
            let status_bg = match env.status {
                EnvStatus::Running => Theme::GREEN,
                EnvStatus::Active | EnvStatus::ReadOnly => Theme::BLUE,
                EnvStatus::Stale | EnvStatus::Rebuildable => Theme::AMBER,
                EnvStatus::OrphanOrBroken => Theme::RED,
            };

            let title_w = (top_cols[0].width as usize).saturating_sub(14).max(10);
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(format!(" {} ", env.status.label()), pill_solid(status_bg)),
                    Span::raw(" "),
                    Span::styled(
                        truncate_middle(&env.name, title_w),
                        Style::default()
                            .fg(Theme::TEXT)
                            .add_modifier(Modifier::BOLD),
                    ),
                ])),
                top_cols[0],
            );

            let mut actions: Vec<(DetailAction, String, Style)> = Vec::new();
            if !env.is_locked() {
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
            if !env.active_pids.is_empty() {
                let any_paused = env.active_pids.iter().any(|p| p.paused);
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
                if is_protected {
                    tr(" [i] 取消白名单 ", " [i] Unprotect ").to_string()
                } else {
                    tr(" [i] 白名单 ", " [i] Protect ").to_string()
                },
                pill_chip(Theme::BLUE),
            ));
            if env.kind.is_python() {
                actions.push((
                    DetailAction::BackupDeps,
                    tr(" [b] 备份 ", " [b] Backup ").to_string(),
                    pill_chip(Theme::PURPLE),
                ));
            }
            actions.push(fold_pill);
            render_action_pills(f, top_cols[1], &actions, &mut state.hits);

            let Some(body_cols) = body_cols else {
                return;
            };

            // 左半：路径 + 文件数 + 重建清单 + 判定依据
            let manifest_col = if env.reconstruct.has_manifest {
                Theme::GREEN
            } else {
                Theme::AMBER
            };
            let mut left_lines = vec![
                Line::from(vec![
                    Span::styled(tr("路径 ", "Path "), Style::default().fg(Theme::MUTED)),
                    Span::styled(
                        truncate_middle(
                            &shorten_home(&env.path),
                            body_cols[0].width.saturating_sub(6) as usize,
                        ),
                        Style::default().fg(Theme::SUBTEXT),
                    ),
                ]),
                Line::from(vec![
                    Span::styled(tr("规模 ", "Info "), Style::default().fg(Theme::MUTED)),
                    Span::styled(format_bytes(env.size_bytes), Theme::size_style(env.size_bytes)),
                    Span::styled(
                        if is_zh() {
                            format!(" · {} 个文件 · ", env.file_count)
                        } else {
                            format!(" · {} files · ", env.file_count)
                        },
                        Style::default().fg(Theme::MUTED),
                    ),
                    Span::styled(env.reconstruct.summary(), Style::default().fg(manifest_col)),
                ]),
                Line::raw(""),
                section_divider(tr("判定依据", "Health Signals"), Theme::ACCENT),
            ];
            for reason in &env.reasons {
                left_lines.push(Line::from(vec![
                    Span::styled("  • ", Style::default().fg(Theme::ACCENT)),
                    Span::styled(reason.clone(), Style::default().fg(Theme::TEXT)),
                ]));
            }
            f.render_widget(
                Paragraph::new(left_lines).wrap(Wrap { trim: false }),
                body_cols[0],
            );

            // 右半（支持滚轮与 [ ] 翻页）：占用进程 & 实时 RAM 占比条
            let mut right_lines = Vec::new();
            if env.active_pids.is_empty() {
                right_lines.push(section_divider(
                    tr("占用进程", "Active Processes"),
                    Theme::MUTED,
                ));
                right_lines.push(Line::raw(""));
                right_lines.push(Line::styled(
                    tr(
                        "  ✓ 当前无运行中进程占用此环境。",
                        "  ✓ No running process holds this environment.",
                    ),
                    Style::default().fg(Theme::SUBTEXT),
                ));
                if env.kind.is_python() {
                    right_lines.push(Line::raw(""));
                    right_lines.push(Line::styled(
                        tr(
                            "  按 b 导出 requirements.txt 依赖清单。",
                            "  Press b to export requirements.txt.",
                        ),
                        Style::default().fg(Theme::MUTED),
                    ));
                }
            } else {
                let proc_hdr = if is_zh() {
                    format!(
                        "占用进程 ({} · RAM {}) · 滚轮/[ ]",
                        env.active_pids.len(),
                        format_bytes(env.total_rss_bytes())
                    )
                } else {
                    format!(
                        "Processes ({} · RAM {}) · wheel/[ ]",
                        env.active_pids.len(),
                        format_bytes(env.total_rss_bytes())
                    )
                };
                right_lines.push(section_divider(proc_hdr, Theme::GREEN));
                let home_str = home_dir().to_string_lossy().into_owned();
                let mut procs = env.active_pids.clone();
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
