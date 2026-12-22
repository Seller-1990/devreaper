use std::cell::Cell;
#[cfg(target_os = "macos")]
use std::process::Command;
use std::sync::atomic::{AtomicU8, Ordering};
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Lang {
    ZhCn = 0,
    En = 1,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::En => "en",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::En => "English",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let norm = raw.trim().to_ascii_lowercase().replace('_', "-");
        if norm.is_empty() || norm == "auto" {
            return None;
        }
        if norm.starts_with("zh") || norm == "chinese" || norm == "cn" {
            return Some(Self::ZhCn);
        }
        if norm.starts_with("en") || norm == "english" {
            return Some(Self::En);
        }
        None
    }

    pub fn flip(self) -> Self {
        match self {
            Self::ZhCn => Self::En,
            Self::En => Self::ZhCn,
        }
    }
}

static ACTIVE_LANG: AtomicU8 = AtomicU8::new(Lang::En as u8);

thread_local! {
    static THREAD_LANG_OVERRIDE: Cell<Option<Lang>> = const { Cell::new(None) };
}

pub fn current_lang() -> Lang {
    if let Some(lang) = THREAD_LANG_OVERRIDE.with(Cell::get) {
        return lang;
    }
    match ACTIVE_LANG.load(Ordering::Relaxed) {
        0 => Lang::ZhCn,
        _ => Lang::En,
    }
}

pub fn set_lang(lang: Lang) {
    ACTIVE_LANG.store(lang as u8, Ordering::Relaxed);
}

/// 在当前线程作用域内临时覆盖语言（供 MCP 单次请求按宿主 locale 渲染双语文案，线程安全、panic 安全）
pub fn with_lang_override<R>(lang: Lang, f: impl FnOnce() -> R) -> R {
    THREAD_LANG_OVERRIDE.with(|cell| {
        struct Guard<'a>(&'a Cell<Option<Lang>>, Option<Lang>);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.set(self.1);
            }
        }
        let prev = cell.replace(Some(lang));
        let _guard = Guard(cell, prev);
        f()
    })
}

pub fn toggle_lang() -> Lang {
    let next = current_lang().flip();
    set_lang(next);
    next
}

/// 4 级优先级检测语言：
/// 1) CLI --lang -> 2) DEVREAPER_LANG -> 3) config.toml -> 4) LC_ALL/LC_MESSAGES/LANG -> 5) macOS AppleLanguages -> 6) En
pub fn init_lang(cli_override: Option<&str>, config_lang: &str) -> Lang {
    let lang = resolve_lang(cli_override, config_lang);
    set_lang(lang);
    lang
}

pub fn resolve_lang(cli_override: Option<&str>, config_lang: &str) -> Lang {
    if let Some(raw) = cli_override
        && let Some(l) = Lang::parse(raw)
    {
        return l;
    }

    if let Ok(raw) = std::env::var("DEVREAPER_LANG")
        && let Some(l) = Lang::parse(&raw)
    {
        return l;
    }

    if let Some(l) = Lang::parse(config_lang) {
        return l;
    }

    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(raw) = std::env::var(var)
            && let Some(l) = parse_posix_locale(&raw)
        {
            return l;
        }
    }

    if let Some(l) = detect_macos_system_lang() {
        return l;
    }

    Lang::En
}

fn parse_posix_locale(raw: &str) -> Option<Lang> {
    let base = raw.split('.').next().unwrap_or(raw);
    let base = base.split('@').next().unwrap_or(base);
    if base.is_empty() || base.eq_ignore_ascii_case("c") || base.eq_ignore_ascii_case("posix") {
        return None;
    }
    Lang::parse(base)
}

#[cfg(target_os = "macos")]
fn detect_macos_system_lang() -> Option<Lang> {
    let out = Command::new("defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    // defaults 输出形如：(\n    "zh-Hans-CN",\n    "en-US"\n)
    for line in text.lines() {
        let cleaned = line.trim().trim_matches(|c| c == '"' || c == ',' || c == '(' || c == ')');
        if let Some(lang) = Lang::parse(cleaned) {
            return Some(lang);
        }
    }
    None
}

#[cfg(not(target_os = "macos"))]
fn detect_macos_system_lang() -> Option<Lang> {
    None
}

#[inline]
pub fn tr<'a>(zh: &'a str, en: &'a str) -> &'a str {
    match current_lang() {
        Lang::ZhCn => zh,
        Lang::En => en,
    }
}

#[inline]
pub fn is_zh() -> bool {
    current_lang() == Lang::ZhCn
}

/// 按终端真实显示宽度右侧补空格（解决中英文宽字符混排对齐问题）
pub fn pad_right(s: &str, target_cols: usize) -> String {
    let w = UnicodeWidthStr::width(s);
    if w >= target_cols {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(target_cols - w))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_various_locale_formats() {
        assert_eq!(Lang::parse("zh-Hans-CN"), Some(Lang::ZhCn));
        assert_eq!(Lang::parse("zh_CN"), Some(Lang::ZhCn));
        assert_eq!(Lang::parse("zh"), Some(Lang::ZhCn));
        assert_eq!(Lang::parse("en-US"), Some(Lang::En));
        assert_eq!(Lang::parse("en"), Some(Lang::En));
        assert_eq!(Lang::parse("auto"), None);
        assert_eq!(parse_posix_locale("zh_CN.UTF-8"), Some(Lang::ZhCn));
        assert_eq!(parse_posix_locale("en_US.UTF-8"), Some(Lang::En));
        assert_eq!(parse_posix_locale("UTF-8"), None);
        assert_eq!(parse_posix_locale("C"), None);
    }

    #[test]
    fn cli_override_takes_precedence() {
        assert_eq!(resolve_lang(Some("en"), "zh"), Lang::En);
        assert_eq!(resolve_lang(Some("zh"), "en"), Lang::ZhCn);
    }

    #[test]
    fn pad_right_accounts_for_cjk_width() {
        let padded = pad_right("中文", 6);
        assert_eq!(UnicodeWidthStr::width(padded.as_str()), 6);
    }
}
