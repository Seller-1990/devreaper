use crate::domain::{EnvStatus, TmpDisposition};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// 高对比现代深空无框层级配色（专为 Ghostty / iTerm2 / macOS Retina 真彩调校）
/// 画布 -> 侧边栏 -> 卡片 -> 交互高亮之间保持明显 RGB 阶跃，无需满屏细线框即可形成清晰纵深感
pub struct Theme;

impl Theme {
    // 清晰分层的表面亮度梯度（肉眼立即可分辨的浮起层次）
    pub const BG_BASE: Color = Color::Rgb(9, 11, 17); // 深邃黑曜石画布与卡片沟槽
    pub const BG_SIDEBAR: Color = Color::Rgb(15, 19, 31); // 顶部无框导航条底色
    pub const BG_CARD: Color = Color::Rgb(23, 28, 43); // 浮起卡片表面（比画布亮 Δ16）
    pub const BG_CARD_ACTIVE: Color = Color::Rgb(28, 35, 54); // 聚焦卡片表面
    pub const BG_TABLE_HEAD: Color = Color::Rgb(17, 21, 34); // 凹陷表头/详情托盘
    pub const BG_FOOTER: Color = Color::Rgb(14, 18, 29); // 底部精简停靠栏
    pub const ROW_BG: Color = Color::Rgb(42, 55, 88); // 列表选中高亮条
    pub const CHIP_BG: Color = Color::Rgb(35, 44, 68); // 按钮/药丸胶囊底色
    pub const MODAL_BG: Color = Color::Rgb(22, 27, 43); // 浮层弹窗底色

    // 霓虹柔和语义色（高辨识度、低视觉疲劳）
    pub const ACCENT: Color = Color::Rgb(110, 214, 255); // Electric Cyan
    pub const GREEN: Color = Color::Rgb(88, 230, 169); // Emerald Mint
    pub const BLUE: Color = Color::Rgb(126, 168, 255); // Cobalt Sky
    pub const AMBER: Color = Color::Rgb(255, 200, 102); // Warm Gold
    pub const RED: Color = Color::Rgb(255, 114, 144); // Coral Pink
    pub const PURPLE: Color = Color::Rgb(196, 158, 255); // Violet Glow

    // 文本与分割线层级
    pub const TEXT: Color = Color::Rgb(236, 241, 252);
    pub const SUBTEXT: Color = Color::Rgb(154, 169, 200);
    pub const MUTED: Color = Color::Rgb(98, 112, 144);
    pub const BORDER: Color = Color::Rgb(44, 54, 80);
    pub const BORDER_FOCUS: Color = Color::Rgb(110, 214, 255);
    pub const TRACK: Color = Color::Rgb(42, 51, 76);

    /// 无框浮起卡片（紧凑 1 列左右留白、0 冗余上下空行，在 100×28 常规窗口里也能完整呈现全部内容）
    pub fn surface<'a>(focused: bool) -> Block<'a> {
        let bg = if focused {
            Self::BG_CARD_ACTIVE
        } else {
            Self::BG_CARD
        };
        Block::default()
            .style(Style::default().bg(bg).fg(Self::TEXT))
            .padding(Padding::horizontal(1))
    }

    /// 左侧带 1 列色条强调的无框卡片（与 `surface()` 基线严格对齐）
    pub fn surface_accent<'a>(accent: Color) -> Block<'a> {
        Block::default()
            .borders(Borders::LEFT)
            .border_type(BorderType::Thick)
            .border_style(Style::default().fg(accent))
            .style(Style::default().bg(Self::BG_CARD_ACTIVE).fg(Self::TEXT))
            .padding(Padding::horizontal(1))
    }

    /// 卡片内精致标题行（`▍ 标题` + 可选右侧辅助标签）
    pub fn panel_title<'a>(title: impl Into<String>, accent: Color) -> Line<'a> {
        Line::from(vec![
            Span::styled("▍ ", Style::default().fg(accent).add_modifier(Modifier::BOLD)),
            Span::styled(
                title.into(),
                Style::default()
                    .fg(Self::TEXT)
                    .add_modifier(Modifier::BOLD),
            ),
        ])
    }

    pub fn size_style(bytes: u64) -> Style {
        const MIB: u64 = 1024 * 1024;
        const GIB: u64 = 1024 * MIB;
        if bytes >= 5 * GIB {
            Style::default().fg(Self::RED).add_modifier(Modifier::BOLD)
        } else if bytes >= GIB {
            Style::default().fg(Self::AMBER).add_modifier(Modifier::BOLD)
        } else if bytes >= 100 * MIB {
            Style::default().fg(Self::BLUE)
        } else {
            Style::default().fg(Self::SUBTEXT)
        }
    }

    pub fn env_status_style(status: EnvStatus) -> Style {
        match status {
            EnvStatus::Running => Style::default().fg(Self::GREEN).add_modifier(Modifier::BOLD),
            EnvStatus::Active | EnvStatus::ReadOnly => Style::default().fg(Self::BLUE),
            EnvStatus::Stale | EnvStatus::Rebuildable => Style::default().fg(Self::AMBER),
            EnvStatus::OrphanOrBroken => {
                Style::default().fg(Self::RED).add_modifier(Modifier::BOLD)
            }
        }
    }

    pub fn tmp_disp_style(disp: TmpDisposition) -> Style {
        match disp {
            TmpDisposition::ProtectedSystem => Style::default().fg(Self::MUTED),
            TmpDisposition::LockedByProcess => {
                Style::default().fg(Self::GREEN).add_modifier(Modifier::BOLD)
            }
            TmpDisposition::KeepLatest => Style::default().fg(Self::BLUE),
            TmpDisposition::CoolingDown => Style::default().fg(Self::AMBER),
            TmpDisposition::Reclaimable => {
                Style::default().fg(Self::RED).add_modifier(Modifier::BOLD)
            }
        }
    }

    pub fn row_selected() -> Style {
        Style::default()
            .bg(Self::ROW_BG)
            .fg(Self::ACCENT)
            .add_modifier(Modifier::BOLD)
    }
}

/// 渲染 3 行高几何像素大字数字（用于概览页核心磁盘空间与可释放空间大号视觉指标）
pub fn big_number_lines<'a>(num: &str, unit: &str, color: Color) -> [Line<'a>; 3] {
    let mut r0 = String::new();
    let mut r1 = String::new();
    let mut r2 = String::new();

    for (i, ch) in num.chars().enumerate() {
        if i > 0 {
            r0.push(' ');
            r1.push(' ');
            r2.push(' ');
        }
        let (a, b, c) = match ch {
            '0' => ("█▀█", "█ █", "▀▀▀"),
            '1' => ("▄█ ", " █ ", "▀▀▀"),
            '2' => ("▀▀█", "▄▀ ", "▀▀▀"),
            '3' => ("▀▀█", "▀▀█", "▀▀▀"),
            '4' => ("█ █", "▀▀█", "  ▀"),
            '5' => ("█▀▀", "▀▀█", "▀▀▀"),
            '6' => ("█▀▀", "█▀█", "▀▀▀"),
            '7' => ("▀▀█", "  █", "  ▀"),
            '8' => ("█▀█", "█▀█", "▀▀▀"),
            '9' => ("█▀█", "▀▀█", "▀▀▀"),
            '.' => (" ", " ", "▄"),
            '-' => ("   ", "▀▀▀", "   "),
            _ => ("  ", "  ", "  "),
        };
        r0.push_str(a);
        r1.push_str(b);
        r2.push_str(c);
    }

    let num_style = Style::default().fg(color).add_modifier(Modifier::BOLD);
    let unit_style = Style::default()
        .fg(Theme::SUBTEXT)
        .add_modifier(Modifier::BOLD);

    [
        Line::from(vec![Span::styled(r0, num_style)]),
        Line::from(vec![Span::styled(r1, num_style)]),
        Line::from(vec![
            Span::styled(r2, num_style),
            Span::styled(format!(" {unit} "), unit_style),
        ]),
    ]
}

/// 把字节数拆成大字数值 + 单位（如 `(138.5, "GiB")`）
pub fn split_bytes_for_hero(bytes: u64) -> (String, &'static str) {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    const TIB: f64 = GIB * 1024.0;
    let b = bytes as f64;
    if b >= TIB {
        (format!("{:.2}", b / TIB), "TiB")
    } else if b >= GIB {
        if b / GIB >= 100.0 {
            (format!("{:.1}", b / GIB), "GiB")
        } else {
            (format!("{:.2}", b / GIB), "GiB")
        }
    } else if b >= MIB {
        (format!("{:.1}", b / MIB), "MiB")
    } else if b >= KIB {
        (format!("{:.0}", b / KIB), "KiB")
    } else {
        (format!("{bytes}"), "B")
    }
}

/// 平滑呼吸灯颜色（正弦波亮度呼吸，不闪烁刺眼）
pub fn pulse_rgb(base: (u8, u8, u8), tick: usize) -> Color {
    let phase = (tick as f64 * 0.16).sin();
    let factor = 0.78 + 0.26 * (phase * 0.5 + 0.5);
    let scale = |c: u8| ((c as f64) * factor).clamp(0.0, 255.0) as u8;
    Color::Rgb(scale(base.0), scale(base.1), scale(base.2))
}

/// 呼吸态状态圆点
pub fn pulse_dot(tick: usize) -> &'static str {
    const DOTS: &[&str] = &["●", "●", "◉", "◉", "●", "●", "◎", "●"];
    DOTS[(tick / 3) % DOTS.len()]
}

pub fn pulse_green(tick: usize) -> Color {
    pulse_rgb((88, 230, 169), tick)
}

pub fn pulse_accent(tick: usize) -> Color {
    pulse_rgb((110, 214, 255), tick)
}

/// 生成高精度分数块水平小进度条（使用 1/8 块字符，8 格宽度也有 64 级视觉精度）
pub fn mini_bar<'a>(width: usize, value: u64, max_val: u64, color: Color) -> Vec<Span<'a>> {
    if width == 0 {
        return Vec::new();
    }
    if max_val == 0 || value == 0 {
        return vec![Span::styled(
            "─".repeat(width),
            Style::default().fg(Theme::TRACK),
        )];
    }
    const FRACS: &[&str] = &["", "▏", "▎", "▍", "▌", "▋", "▊", "▉", "█"];
    let ratio = (value as f64 / max_val as f64).clamp(0.0, 1.0);
    let eighths = ((ratio * (width * 8) as f64).round() as usize).max(1);
    let full = (eighths / 8).min(width);
    let rem = if full < width { eighths % 8 } else { 0 };
    let empty = width.saturating_sub(full + usize::from(rem > 0));

    let mut spans = Vec::new();
    if full > 0 {
        spans.push(Span::styled("█".repeat(full), Style::default().fg(color)));
    }
    if rem > 0 {
        spans.push(Span::styled(FRACS[rem], Style::default().fg(color)));
    }
    if empty > 0 {
        spans.push(Span::styled(
            "─".repeat(empty),
            Style::default().fg(Theme::TRACK),
        ));
    }
    spans
}

/// 生成带缓动动画与微流光效果的分段彩色磁盘进度条
pub fn build_animated_segmented_bar<'a>(
    width: usize,
    segments: &[(u64, Color)],
    total: u64,
    ease: f64,
    tick: usize,
) -> Vec<Span<'a>> {
    if width == 0 || total == 0 {
        return vec![Span::styled(
            "━".repeat(width),
            Style::default().fg(Theme::TRACK),
        )];
    }

    let progress = ease.clamp(0.05, 1.0);
    let mut cells: Vec<Color> = Vec::with_capacity(width);
    for (val, color) in segments {
        if *val == 0 || cells.len() >= width {
            continue;
        }
        let ratio = (*val as f64 * progress) / (total as f64);
        let mut count = (ratio * width as f64).round() as usize;
        if count == 0 && ratio > 0.004 {
            count = 1;
        }
        count = count.min(width - cells.len());
        for _ in 0..count {
            cells.push(*color);
        }
    }

    let filled_len = cells.len();
    let shimmer_cycle = width.max(24) + 32;
    let shimmer_pos = tick % shimmer_cycle;

    let mut spans = Vec::with_capacity(width);
    for (i, color) in cells.into_iter().enumerate() {
        let is_shimmer = i == shimmer_pos || i + 1 == shimmer_pos;
        let final_color = if is_shimmer {
            brighten(color, 42)
        } else {
            color
        };
        spans.push(Span::styled("█", Style::default().fg(final_color)));
    }

    if filled_len < width {
        spans.push(Span::styled(
            "━".repeat(width - filled_len),
            Style::default().fg(Theme::TRACK),
        ));
    }

    spans
}

/// 生成扫描/后台清理时的柔和流光波浪条
pub fn animated_wave_bar<'a>(width: usize, tick: usize, color: Color) -> Vec<Span<'a>> {
    if width == 0 {
        return Vec::new();
    }
    let period = (width * 2).max(2);
    let step = tick % period;
    let head = if step < width {
        step
    } else {
        period.saturating_sub(step + 1)
    };
    let tail_color = dim_color(color, 0.45);
    let mut spans = Vec::with_capacity(width);
    for i in 0..width {
        let dist = head.abs_diff(i);
        let (ch, c) = match dist {
            0 => ("━", brighten(color, 45)),
            1 => ("━", color),
            2 => ("─", tail_color),
            _ => ("─", Theme::TRACK),
        };
        spans.push(Span::styled(ch, Style::default().fg(c)));
    }
    spans
}

/// 详情面板精致分组标题
pub fn section_divider<'a>(title: impl Into<String>, color: Color) -> Line<'a> {
    Line::from(vec![
        Span::styled("▍ ", Style::default().fg(color).add_modifier(Modifier::BOLD)),
        Span::styled(
            title.into(),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ),
    ])
}

/// 弹窗打开时柔暗整个底层画面，让浮层像原生 Sheet 一样浮起
pub fn dim_backdrop(f: &mut Frame, area: Rect) {
    let buf = f.buffer_mut();
    for y in area.y..area.y.saturating_add(area.height) {
        for x in area.x..area.x.saturating_add(area.width) {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_fg(dim_color(cell.fg, 0.36));
                cell.set_bg(dim_color(cell.bg, 0.48));
            }
        }
    }
}

pub fn brighten(color: Color, delta: u8) -> Color {
    match color {
        Color::Rgb(r, g, b) => Color::Rgb(
            r.saturating_add(delta),
            g.saturating_add(delta),
            b.saturating_add(delta),
        ),
        other => other,
    }
}

pub fn dim_color(color: Color, factor: f64) -> Color {
    match color {
        Color::Rgb(r, g, b) => Color::Rgb(
            ((r as f64) * factor) as u8,
            ((g as f64) * factor) as u8,
            ((b as f64) * factor) as u8,
        ),
        Color::Reset => Color::Rgb(6, 8, 13),
        other => other,
    }
}

pub fn spinner_frame(tick: usize) -> &'static str {
    const FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
    FRAMES[tick % FRAMES.len()]
}

/// 按终端显示宽度安全截断文本（兼容中英文混排），超出时末尾补 `…`
pub fn truncate_width(s: &str, max_w: usize) -> String {
    if max_w == 0 {
        return String::new();
    }
    if UnicodeWidthStr::width(s) <= max_w {
        return s.to_string();
    }
    if max_w == 1 {
        return "…".to_string();
    }
    let mut out = String::new();
    let mut w = 0usize;
    let limit = max_w - 1;
    for ch in s.chars() {
        let cw = ch.width().unwrap_or(0);
        if w + cw > limit {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}

/// 路径智能中段省略：优先保留开头项目名与结尾关键目录名（如 `Unis/…/frontend/.venv`）
pub fn truncate_middle(s: &str, max_w: usize) -> String {
    if max_w == 0 {
        return String::new();
    }
    if UnicodeWidthStr::width(s) <= max_w {
        return s.to_string();
    }
    if max_w <= 6 {
        return truncate_width(s, max_w);
    }
    let tail_budget = (max_w - 1) * 3 / 5;
    let head_budget = (max_w - 1).saturating_sub(tail_budget);

    let mut head = String::new();
    let mut hw = 0usize;
    for ch in s.chars() {
        let cw = ch.width().unwrap_or(0);
        if hw + cw > head_budget {
            break;
        }
        head.push(ch);
        hw += cw;
    }

    let mut tail_chars: Vec<char> = Vec::new();
    let mut tw = 0usize;
    for ch in s.chars().rev() {
        let cw = ch.width().unwrap_or(0);
        if tw + cw > tail_budget {
            break;
        }
        tail_chars.push(ch);
        tw += cw;
    }
    tail_chars.reverse();
    let tail: String = tail_chars.into_iter().collect();
    format!("{head}…{tail}")
}
