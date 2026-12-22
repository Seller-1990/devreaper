use crate::domain::{EnvStatus, format_bytes};
use crate::i18n::{is_zh, pad_right, tr};
use crate::tui::state::{AppState, OverviewTarget, Tab};
use crate::tui::theme::{
    Theme, animated_wave_bar, big_number_lines, build_animated_segmented_bar, mini_bar,
    pulse_accent, pulse_dot, pulse_green, split_bytes_for_hero, truncate_middle,
    truncate_width,
};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

pub fn render(f: &mut Frame, area: Rect, state: &mut AppState) {
    if state.report.is_none() {
        let block = Theme::surface(true);
        let inner = block.inner(area);
        f.render_widget(block, area);

        let v_pad = inner.height.saturating_sub(7) / 2;
        let mut lines = Vec::new();
        for _ in 0..v_pad {
            lines.push(Line::raw(""));
        }
        lines.push(Line::from(vec![
            Span::styled(
                "❖ ",
                Style::default()
                    .fg(pulse_accent(state.ui_tick))
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "Dev",
                Style::default()
                    .fg(Theme::ACCENT)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "Reaper",
                Style::default()
                    .fg(Theme::GREEN)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
        lines.push(Line::raw(""));
        lines.push(Line::from(animated_wave_bar(
            (inner.width as usize).clamp(20, 48),
            state.ui_tick,
            Theme::ACCENT,
        )));
        lines.push(Line::raw(""));
        lines.push(Line::from(vec![Span::styled(
            state.scan_stage.clone(),
            Style::default()
                .fg(Theme::TEXT)
                .add_modifier(Modifier::BOLD),
        )]));
        lines.push(Line::styled(
            tr(
                "顺手翻查 node_modules、target 和 /tmp 又偷偷长胖了多少（全程只读）",
                "Checking how much weight node_modules, target & /tmp quietly gained (read-only)",
            ),
            Style::default().fg(Theme::MUTED),
        ));

        f.render_widget(Paragraph::new(lines).alignment(Alignment::Center), inner);
        return;
    }

    let multi_disk = state.effective_disks().len() > 1;
    let hero_h = if multi_disk { 8 } else { 7 };

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .spacing(1)
        .constraints([
            Constraint::Length(hero_h),
            Constraint::Length(3),
            Constraint::Min(8),
        ])
        .split(area);

    render_unified_hero(f, rows[0], state);
    render_module_strip(f, rows[1], state);
    render_asymmetric_bento(f, rows[2], state);
}

/// 顶部 100% 全宽一体化存储总览卡：双大字指标 + 整行流光进度条 + 完整图例，96 列也零裁切
fn render_unified_hero(f: &mut Frame, area: Rect, state: &mut AppState) {
    let report = state.report.as_ref().unwrap();
    let disks: Vec<_> = (0..=state.live_disks.len())
        .filter_map(|i| state.disk_option(i))
        .collect();
    let Some(disk) = state.disk_display() else {
        return;
    };

    let block = Theme::surface(true);
    let inner = block.inner(area);
    f.render_widget(block, area);

    let env_bytes = report.total_env_bytes();
    let tmp_bytes = report.total_tmp_bytes();
    let cache_bytes = report.occupied_cache_bytes();
    let other_used = disk
        .used_bytes
        .saturating_sub(env_bytes)
        .saturating_sub(tmp_bytes)
        .saturating_sub(cache_bytes);

    let low_threshold = (state.config.guard.low_disk_alert_gb * 1024.0 * 1024.0 * 1024.0) as u64;
    let is_low = disk.available_bytes < low_threshold;
    let used_pct = if disk.total_bytes > 0 {
        (disk.used_bytes as f64 / disk.total_bytes as f64) * 100.0
    } else {
        0.0
    };

    let mut constraints = vec![
        Constraint::Length(1), // 抬头
        Constraint::Length(3), // 左右双大字 KPI
        Constraint::Length(1), // 留白
        Constraint::Length(1), // 全宽彩色分段流光条
        Constraint::Length(1), // 图例
    ];
    if disks.len() > 1 {
        constraints.push(Constraint::Length(1));
    }
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(inner);

    // 抬头：左磁盘信息，右实时监测状态
    let hdr = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
        .split(rows[0]);
    let disk_hdr = if state.all_disks_selected() {
        let n = state.live_disks.len();
        let counts = match (is_zh(), state.drive_count()) {
            (true, Some(d)) => format!("{d} 块磁盘 · {n} 个卷"),
            (false, Some(1)) => format!("1 drive · {n} volumes"),
            (false, Some(d)) => format!("{d} drives · {n} volumes"),
            (true, None) => format!("{n} 个卷"),
            (false, None) => format!("{n} volumes"),
        };
        format!(
            "{} · {} · {}",
            disk.name,
            format_bytes(disk.total_bytes),
            counts
        )
    } else if is_zh() {
        format!(
            "磁盘健康 · {} ({} · 已用 {:.1}%)",
            disk.name,
            format_bytes(disk.total_bytes),
            used_pct
        )
    } else {
        format!(
            "Disk Health · {} ({} · {:.1}% used)",
            disk.name,
            format_bytes(disk.total_bytes),
            used_pct
        )
    };
    f.render_widget(
        Paragraph::new(Theme::panel_title(disk_hdr, Theme::ACCENT)),
        hdr[0],
    );
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                format!("{} ", pulse_dot(state.ui_tick)),
                Style::default().fg(pulse_green(state.ui_tick)),
            ),
            Span::styled(
                if is_zh() {
                    format!("2s 实时水位 · 扫描 {}ms", report.duration_ms)
                } else {
                    format!("Live 2s · scan {}ms", report.duration_ms)
                },
                Style::default().fg(Theme::MUTED),
            ),
        ]))
        .alignment(Alignment::Right),
        hdr[1],
    );

    // 中部双大字区：左「可用空间」，右「安全可释放 + CTA 按钮」
    let kpi_cols = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(2)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(rows[1]);

    // 左大字
    let (avail_num, avail_unit) = split_bytes_for_hero(disk.available_bytes);
    let avail_col = if is_low { Theme::RED } else { Theme::ACCENT };
    let l_split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(22), Constraint::Min(10)])
        .split(kpi_cols[0]);
    f.render_widget(
        Paragraph::new(big_number_lines(&avail_num, avail_unit, avail_col).to_vec()),
        l_split[0],
    );
    f.render_widget(
        Paragraph::new(vec![
            Line::styled(
                tr("当前可用空间", "Available Free"),
                Style::default()
                    .fg(Theme::TEXT)
                    .add_modifier(Modifier::BOLD),
            ),
            Line::from(vec![
                Span::styled(tr("已用 ", "Used "), Style::default().fg(Theme::MUTED)),
                Span::styled(
                    format_bytes(disk.used_bytes),
                    Style::default().fg(Theme::SUBTEXT),
                ),
            ]),
            Line::from(vec![
                Span::styled(tr("隔离 ", "Vault "), Style::default().fg(Theme::MUTED)),
                Span::styled(
                    format!(
                        "{} ({}h)",
                        format_bytes(state.quarantine_total_bytes()),
                        state.config.quarantine.retention_hours
                    ),
                    Style::default().fg(Theme::ACCENT),
                ),
            ]),
        ]),
        l_split[1],
    );

    // 右大字 + 一键清理按钮
    let safe_reclaim = report.total_reclaimable_bytes();
    let total_with_cache = safe_reclaim + report.cleanable_cache_bytes();
    let (rec_num, rec_unit) = split_bytes_for_hero(total_with_cache);
    let rec_col = if total_with_cache > 0 {
        Theme::GREEN
    } else {
        Theme::SUBTEXT
    };
    let r_split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(22), Constraint::Min(14)])
        .split(kpi_cols[1]);
    f.render_widget(
        Paragraph::new(big_number_lines(&rec_num, rec_unit, rec_col).to_vec()),
        r_split[0],
    );

    let target = state.overview_cleanup_target();
    let cta_label = match target {
        Some(OverviewTarget::OpenClean) => tr(" [c] 预览清理 ", " [c] Preview ").to_owned(),
        Some(OverviewTarget::OpenCaches) => format!(
            " [{}] {} ",
            Tab::Caches.key_hint(),
            tr("查看开发缓存", "Review caches")
        ),
        _ => tr("暂无可清理项", "Nothing to clean").to_owned(),
    };
    let cta_w = UnicodeWidthStr::width(cta_label.as_str()) as u16;
    if r_split[1].height >= 3
        && let Some(action) = target
    {
        state.hits.overview_targets.push((
            action,
            Rect::new(
                r_split[1].x,
                r_split[1].y + 2,
                cta_w.min(r_split[1].width),
                1,
            ),
        ));
    }
    f.render_widget(
        Paragraph::new(vec![
            Line::styled(
                tr("预计可释放总额", "Estimated reclaim"),
                Style::default()
                    .fg(Theme::TEXT)
                    .add_modifier(Modifier::BOLD),
            ),
            Line::from(vec![Span::styled(
                truncate_width(
                    &format!(
                        "{} {} · {} {}",
                        tr("可清", "Free"),
                        format_bytes(safe_reclaim),
                        tr("缓存", "Cache"),
                        format_bytes(report.cleanable_cache_bytes()),
                    ),
                    r_split[1].width as usize,
                ),
                Style::default().fg(Theme::SUBTEXT),
            )]),
            Line::from(vec![Span::styled(
                cta_label,
                if target.is_some() {
                    Style::default()
                        .fg(Theme::BG_BASE)
                        .bg(Theme::GREEN)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Theme::MUTED)
                },
            )]),
        ]),
        r_split[1],
    );

    // 全宽流光分段进度条
    let bar_spans = build_animated_segmented_bar(
        rows[3].width as usize,
        &[
            (other_used, Theme::MUTED),
            (env_bytes, Theme::BLUE),
            (cache_bytes, Theme::PURPLE),
            (tmp_bytes, Theme::RED),
        ],
        disk.total_bytes,
        state.bar_anim,
        state.ui_tick,
    );
    f.render_widget(Paragraph::new(Line::from(bar_spans)), rows[3]);

    // 清晰完整图例
    let legend = Line::from(vec![
        Span::styled("● ", Style::default().fg(Theme::MUTED)),
        Span::styled(
            format!("{} {}   ", tr("系统", "System"), format_bytes(other_used)),
            Style::default().fg(Theme::SUBTEXT),
        ),
        Span::styled("● ", Style::default().fg(Theme::BLUE)),
        Span::styled(
            format!("{} {}   ", tr("虚拟环境", "Envs"), format_bytes(env_bytes)),
            Style::default().fg(Theme::SUBTEXT),
        ),
        Span::styled("● ", Style::default().fg(Theme::PURPLE)),
        Span::styled(
            format!("{} {}   ", tr("开发缓存", "Caches"), format_bytes(cache_bytes)),
            Style::default().fg(Theme::SUBTEXT),
        ),
        Span::styled("● ", Style::default().fg(Theme::RED)),
        Span::styled(
            format!("{} {}   ", tr("临时盘", "Temp"), format_bytes(tmp_bytes)),
            Style::default().fg(Theme::SUBTEXT),
        ),
        Span::styled("━ ", Style::default().fg(Theme::TRACK)),
        Span::styled(tr("可用空间", "Free"), Style::default().fg(Theme::MUTED)),
    ]);
    f.render_widget(Paragraph::new(legend), rows[4]);

    if disks.len() > 1 && rows.len() > 5 {
        let row = rows[5];
        let hint = Span::styled(
            tr("切换磁盘 [d]  ", "Disks [d]  "),
            Style::default().fg(Theme::MUTED),
        );
        let hint_w = (hint.width() as u16).min(row.width);
        state.hits.overview_targets.push((
            OverviewTarget::CycleDisk,
            Rect::new(row.x, row.y, hint_w, row.height),
        ));
        let mut x = row.x + hint_w;
        let mut pills = vec![hint];
        let available = row.right().saturating_sub(x) as usize;
        let budget = (available + 1) / disks.len();
        let with_sizes = disks
            .iter()
            .map(|d| d.name.width() + format_bytes(d.available_bytes).width() + 4)
            .sum::<usize>()
            <= available + 1;
        // Show All first while keeping each hit target bound to its original index.
        let all = disks.len() - 1;
        for i in std::iter::once(all).chain(0..all) {
            let d = &disks[i];
            if x >= row.right() {
                break;
            }
            let label = if with_sizes {
                format!(" {} {} ", d.name, format_bytes(d.available_bytes))
            } else {
                format!(
                    " {} ",
                    truncate_middle(&d.name, budget.saturating_sub(3).max(1))
                )
            };
            let st = if i == state.active_disk_idx {
                Style::default()
                    .fg(Theme::BG_BASE)
                    .bg(Theme::ACCENT)
                    .add_modifier(Modifier::BOLD)
            } else if state.hovered_disk == Some(i) {
                Style::default()
                    .fg(Theme::ACCENT)
                    .bg(Theme::CHIP_BG)
                    .add_modifier(Modifier::UNDERLINED)
            } else if d.available_bytes < low_threshold {
                Style::default().fg(Theme::RED).bg(Theme::CHIP_BG)
            } else {
                Style::default().fg(Theme::SUBTEXT).bg(Theme::CHIP_BG)
            };
            let pill = Span::styled(label, st);
            let w = (pill.width() as u16).min(row.right() - x);
            state.hits.overview_targets.push((
                OverviewTarget::SelectDisk(i),
                Rect::new(x, row.y, w, row.height),
            ));
            x = x.saturating_add(w).saturating_add(1);
            pills.push(pill);
            pills.push(Span::raw(" "));
        }
        f.render_widget(Paragraph::new(Line::from(pills)), rows[5]);
    }
}

/// 4 模块紧凑可点击状态条（每张卡严格控制 3 行短文案，96 列窗口也绝不裁字）
fn render_module_strip(f: &mut Frame, area: Rect, state: &mut AppState) {
    let report = state.report.as_ref().unwrap();
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([
            Constraint::Ratio(1, 4),
            Constraint::Ratio(1, 4),
            Constraint::Ratio(1, 4),
            Constraint::Ratio(1, 4),
        ])
        .split(area);

    state
        .hits
        .overview_targets
        .push((OverviewTarget::GoTab(Tab::Envs), cols[0]));
    state
        .hits
        .overview_targets
        .push((OverviewTarget::GoTab(Tab::Temp), cols[1]));
    state
        .hits
        .overview_targets
        .push((OverviewTarget::GoTab(Tab::Caches), cols[2]));
    state
        .hits
        .overview_targets
        .push((OverviewTarget::GoTab(Tab::Guard), cols[3]));

    // 卡 1：虚拟环境
    let run_n = report.running_env_count();
    let c1 = vec![
        Theme::panel_title(
            format!("{} ({})", tr("虚拟环境", "Envs"), report.envs.len()),
            Theme::BLUE,
        ),
        Line::from(vec![
            Span::styled(
                format_bytes(report.total_env_bytes()),
                Theme::size_style(report.total_env_bytes()),
            ),
            Span::styled(
                format!(" · {run_n}{}", tr("运行", " running")),
                Style::default().fg(if run_n > 0 { Theme::GREEN } else { Theme::MUTED }),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                format!("{} {}", tr("可清", "Free"), format_bytes(report.reclaimable_env_bytes())),
                Style::default().fg(Theme::GREEN),
            ),
            Span::styled(
                format!(" · ◆{}", report.runtimes.len()),
                Style::default().fg(Theme::ACCENT),
            ),
        ]),
    ];
    f.render_widget(Paragraph::new(c1).block(Theme::surface(false)), cols[0]);

    // 卡 2：临时盘
    let c2 = vec![
        Theme::panel_title(
            format!("{} ({})", tr("临时盘", "Temp"), report.tmp_groups.len()),
            Theme::RED,
        ),
        Line::from(vec![
            Span::styled(
                format_bytes(report.total_tmp_bytes()),
                Theme::size_style(report.total_tmp_bytes()),
            ),
            Span::styled(
                format!(" · 24h {}", format_bytes(report.tmp_last_24h_bytes)),
                Style::default().fg(Theme::MUTED),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                format!("{} {}", tr("可收", "Free"), format_bytes(report.reclaimable_tmp_bytes())),
                Style::default().fg(Theme::GREEN),
            ),
            Span::styled(
                format!(" · 🛡{}", report.tmp_protected_count),
                Style::default().fg(Theme::MUTED),
            ),
        ]),
    ];
    f.render_widget(Paragraph::new(c2).block(Theme::surface(false)), cols[1]);

    // 卡 3：开发缓存
    let c3 = vec![
        Theme::panel_title(
            format!("{} ({})", tr("开发缓存", "Caches"), report.visible_caches().count()),
            Theme::PURPLE,
        ),
        Line::styled(
            format_bytes(report.occupied_cache_bytes()),
            Style::default()
                .fg(Theme::PURPLE)
                .add_modifier(Modifier::BOLD),
        ),
        Line::styled(
            format!(
                "{} {}",
                tr("预计可释放", "Est. savings"),
                crate::domain::format_cache_estimate(
                    report.occupied_cache_bytes(),
                    report.cleanable_cache_bytes(),
                ),
            ),
            Style::default().fg(Theme::GREEN),
        ),
    ];
    f.render_widget(Paragraph::new(c3).block(Theme::surface(false)), cols[2]);

    // 卡 4：防爆守卫
    let gs = &state.guard_status;
    let g_block = if gs.running {
        Theme::surface_accent(Theme::GREEN)
    } else {
        Theme::surface(false)
    };
    let c4 = vec![
        Theme::panel_title(tr("防爆守卫 · 整机", "System Guard"), Theme::GREEN),
        if gs.running {
            Line::from(vec![
                Span::styled(
                    format!("{} ", pulse_dot(state.ui_tick)),
                    Style::default().fg(pulse_green(state.ui_tick)),
                ),
                Span::styled(
                    tr("运行中", "Active"),
                    Style::default()
                        .fg(Theme::GREEN)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!(" · {} {:.0}G", tr("上限", "Limit"), state.config.guard.tmp_max_gb),
                    Style::default().fg(Theme::MUTED),
                ),
            ])
        } else {
            Line::styled(
                tr("○ 未启动 · 点此开启", "○ Stopped · click"),
                Style::default()
                    .fg(Theme::AMBER)
                    .add_modifier(Modifier::BOLD),
            )
        },
        Line::from(vec![
            Span::styled(tr("隔离仓 ", "Vault "), Style::default().fg(Theme::MUTED)),
            Span::styled(
                format!(
                    "{} ({})",
                    state.quarantine_items.len(),
                    format_bytes(state.quarantine_total_bytes())
                ),
                Style::default().fg(Theme::ACCENT),
            ),
        ]),
    ];
    f.render_widget(Paragraph::new(c4).block(g_block), cols[3]);
}

/// 底部非对称 Bento 榜单：左 50% 高卡「虚拟环境大户」，右 50% 上下平分「临时盘大户」+「开发缓存」
/// 每张卡片都有 55+ 列充裕宽度，且三类数据永远独立可见、绝不互相挤出屏幕
fn render_asymmetric_bento(f: &mut Frame, area: Rect, state: &mut AppState) {
    let report = state.report.as_ref().unwrap();
    let anim = state.bar_anim.clamp(0.05, 1.0);

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(area);

    let right_stack = Layout::default()
        .direction(Direction::Vertical)
        .spacing(1)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(cols[1]);

    state
        .hits
        .overview_targets
        .push((OverviewTarget::GoTab(Tab::Envs), cols[0]));
    state
        .hits
        .overview_targets
        .push((OverviewTarget::GoTab(Tab::Temp), right_stack[0]));
    state
        .hits
        .overview_targets
        .push((OverviewTarget::GoTab(Tab::Caches), right_stack[1]));
    state.hits.cache_card_rect = Some(right_stack[1]);

    // 左高卡：虚拟环境大户 Top
    let env_block = Theme::surface(false);
    let env_inner = env_block.inner(cols[0]);
    let env_rows = env_inner.height.saturating_sub(1) as usize;
    let mut envs_sorted = report.envs.clone();
    envs_sorted.sort_by_key(|item| std::cmp::Reverse(item.size_bytes));
    let mut env_lines = vec![Theme::panel_title(
        tr("虚拟环境大户 Top · 点击进入", "Largest Environments · Click"),
        Theme::BLUE,
    )];
    if envs_sorted.is_empty() {
        env_lines.push(Line::styled(
            tr(
                "扫描范围内未发现环境。",
                "No environments in the scanned paths.",
            ),
            Style::default().fg(Theme::MUTED),
        ));
    } else {
        let max_env = envs_sorted
            .first()
            .map(|e| e.size_bytes)
            .unwrap_or(1)
            .max(1);
        let name_w = (env_inner.width as usize).saturating_sub(21).max(12);
        for e in envs_sorted.iter().take(env_rows) {
            let scaled = ((e.size_bytes as f64) * anim).round() as u64;
            let (icon, col) = match e.status {
                EnvStatus::Running => (pulse_dot(state.ui_tick), Theme::GREEN),
                EnvStatus::Active => ("◐", Theme::BLUE),
                EnvStatus::ReadOnly => ("◌", Theme::BLUE),
                EnvStatus::Stale => ("○", Theme::AMBER),
                EnvStatus::Rebuildable => ("↻", Theme::AMBER),
                EnvStatus::OrphanOrBroken => ("✕", Theme::RED),
            };
            let mut s = mini_bar(6, scaled, max_env, col);
            s.push(Span::styled(
                format!(" {:>9} ", format_bytes(e.size_bytes)),
                Theme::size_style(e.size_bytes),
            ));
            s.push(Span::styled(
                format!("{icon} "),
                Style::default().fg(col).add_modifier(Modifier::BOLD),
            ));
            s.push(Span::styled(
                truncate_middle(&state.scoped_name(e.dev_id, &e.name), name_w),
                Style::default().fg(Theme::TEXT),
            ));
            env_lines.push(Line::from(s));
        }
    }
    f.render_widget(Paragraph::new(env_lines).block(env_block), cols[0]);

    // 右上卡：临时目录大户 Top
    let tmp_block = Theme::surface(false);
    let tmp_inner = tmp_block.inner(right_stack[0]);
    let tmp_rows = tmp_inner.height.saturating_sub(1) as usize;
    let mut tmp_lines = vec![Theme::panel_title(
        tr("临时目录大户 Top · 点击进入", "Top Temp Groups · Click"),
        Theme::RED,
    )];
    if report.tmp_groups.is_empty() {
        tmp_lines.push(Line::styled(
            tr("没有匹配的临时目录。", "No matching temp groups."),
            Style::default().fg(Theme::GREEN),
        ));
    } else {
        let max_tmp = report
            .tmp_groups
            .iter()
            .take(tmp_rows)
            .map(|g| g.total_bytes)
            .max()
            .unwrap_or(1)
            .max(1);
        let name_w = (tmp_inner.width as usize).saturating_sub(36).max(8);
        for g in report.tmp_groups.iter().take(tmp_rows) {
            let scaled = ((g.total_bytes as f64) * anim).round() as u64;
            let col = if g.total_bytes >= 1024 * 1024 * 1024 {
                Theme::RED
            } else if g.total_bytes >= 100 * 1024 * 1024 {
                Theme::AMBER
            } else {
                Theme::BLUE
            };
            let mut s = mini_bar(6, scaled, max_tmp, col);
            s.push(Span::styled(
                format!(" {:>9}  ", format_bytes(g.total_bytes)),
                Theme::size_style(g.total_bytes),
            ));
            s.push(Span::styled(
                pad_right(
                    &truncate_middle(&state.scoped_name(g.dev_id, &g.group_key), name_w),
                    name_w,
                ),
                Style::default().fg(Theme::TEXT),
            ));
            s.push(Span::styled(
                format!(" {} {}", tr("可收", "free"), format_bytes(g.reclaimable_bytes)),
                Style::default().fg(if g.reclaimable_bytes > 0 {
                    Theme::GREEN
                } else {
                    Theme::MUTED
                }),
            ));
            tmp_lines.push(Line::from(s));
        }
    }
    f.render_widget(Paragraph::new(tmp_lines).block(tmp_block), right_stack[0]);

    // 右下卡：开发缓存 Top（永不被裁切）
    let cache_block = Theme::surface(false);
    let cache_inner = cache_block.inner(right_stack[1]);
    let cache_rows = cache_inner.height.saturating_sub(1) as usize;
    let mut cache_lines = vec![Theme::panel_title(
        format!(
            "{} [{}]",
            tr("开发缓存 · 点击或按", "Developer caches · Click or press"),
            Tab::Caches.key_hint()
        ),
        Theme::PURPLE,
    )];
    if report.visible_caches().next().is_none() {
        cache_lines.push(Line::styled(
            tr("没有匹配的开发缓存。", "No matching caches."),
            Style::default().fg(Theme::GREEN),
        ));
    } else {
        let mut by_size: Vec<_> = report.visible_caches().collect();
        by_size.sort_by_key(|c| std::cmp::Reverse(c.size_bytes));
        let max_c = by_size[0].size_bytes;
        let name_w = (cache_inner.width as usize).saturating_sub(19).max(12);
        for c in by_size.into_iter().take(cache_rows) {
            let scaled = ((c.size_bytes as f64) * anim).round() as u64;
            let mut s = mini_bar(6, scaled, max_c, Theme::PURPLE);
            s.push(Span::styled(
                format!(" {:>9}  ", format_bytes(c.size_bytes)),
                Style::default()
                    .fg(Theme::PURPLE)
                    .add_modifier(Modifier::BOLD),
            ));
            s.push(Span::styled(
                pad_right(
                    &truncate_middle(&state.scoped_name(c.dev_id, &c.name), name_w),
                    name_w,
                ),
                Style::default().fg(Theme::TEXT),
            ));
            cache_lines.push(Line::from(s));
        }
    }
    f.render_widget(Paragraph::new(cache_lines).block(cache_block), right_stack[1]);
}
