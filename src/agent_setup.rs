pub(crate) mod hooks;
pub(crate) mod plugins;

use crate::config::{home_dir, shorten_home};
use crate::i18n::is_zh;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetupComponents {
    pub skill: bool,
    pub mcp: bool,
    pub hooks: bool,
}

impl SetupComponents {
    pub const ALL: Self = Self {
        skill: true,
        mcp: true,
        hooks: true,
    };
}

#[derive(Debug, Clone, Serialize)]
pub struct SetupChangeItem {
    pub agent: String,
    pub component: String,
    pub path: String,
    pub short_path: String,
    pub status: String, // "updated" | "unchanged" | "removed" | "would_update" | "would_remove" | "skipped" | "error"
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SetupReport {
    pub dry_run: bool,
    pub uninstall: bool,
    pub binary_path: String,
    pub changes: Vec<SetupChangeItem>,
}

impl SetupReport {
    pub fn has_errors(&self) -> bool {
        self.changes.iter().any(|c| c.status == "error")
    }

    pub fn changed_count(&self) -> usize {
        self.changes
            .iter()
            .filter(|c| matches!(c.status.as_str(), "updated" | "removed" | "would_update" | "would_remove"))
            .count()
    }
}

pub fn resolve_devreaper_binary(home: &Path) -> String {
    let bin_name = if cfg!(windows) {
        "devreaper.exe"
    } else {
        "devreaper"
    };
    let local_bin = home.join(".local/bin").join(bin_name);
    if local_bin.is_file() {
        return local_bin.display().to_string();
    }
    let cargo_bin = home.join(".cargo/bin").join(bin_name);
    if cargo_bin.is_file() {
        return cargo_bin.display().to_string();
    }
    if let Ok(exe) = std::env::current_exe() {
        return exe.display().to_string();
    }
    bin_name.to_string()
}

pub fn run_agent_setup_default(
    target: &str,
    components: SetupComponents,
    dry_run: bool,
    uninstall: bool,
) -> Result<SetupReport, String> {
    let home = home_dir();
    let bin = resolve_devreaper_binary(&home);
    run_agent_setup(&home, &bin, target, components, dry_run, uninstall)
}

/// 安全地为本机 AI Agent 配置或移除 DevReaper 的 Skill、MCP Server 与 Hook。
/// - 仅合并 `devreaper` 节点，保留用户原有全部配置
/// - 写入前做原子替换（`.tmp` + rename）并在首次修改时生成 `.devreaper.bak` 备份
pub fn run_agent_setup(
    home: &Path,
    binary_path: &str,
    target: &str,
    components: SetupComponents,
    dry_run: bool,
    uninstall: bool,
) -> Result<SetupReport, String> {
    let targets = resolve_targets(home, target)?;
    let mut changes = Vec::new();

    for agent in targets {
        if components.skill {
            changes.push(apply_skill_for_agent(home, agent, dry_run, uninstall));
        }
        if components.mcp
            && let Some(c) = apply_mcp_for_agent(home, binary_path, agent, dry_run, uninstall) {
                changes.push(c);
            }
        if components.hooks {
            if matches!(agent, "opencode" | "pi" | "dsh") {
                changes.extend(plugins::setup(home, agent, binary_path, dry_run, uninstall));
            } else if let Some(c) = apply_hooks_for_agent(home, binary_path, agent, dry_run, uninstall) {
                changes.push(c);
            }
        }
    }

    Ok(SetupReport {
        dry_run,
        uninstall,
        binary_path: binary_path.to_string(),
        changes,
    })
}

pub(crate) fn has_pi_app() -> bool {
    Path::new("/Applications/Pi.app").exists()
}

pub(crate) fn dsh_dir(home: &Path) -> PathBuf {
    override_dir(home, "DSH_HOME").unwrap_or_else(|| home.join(".dsh"))
}

pub(crate) fn opencode_dir(home: &Path) -> PathBuf {
    override_dir(home, "XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config")).join("opencode")
}

fn pi_dir(home: &Path) -> PathBuf {
    if cfg!(target_os = "linux") && let Some(base) = override_dir(home, "XDG_CONFIG_HOME") {
        return base.join("pi");
    }
    home.join(".config/pi")
}

pub(crate) fn has_pi_desktop(home: &Path, pi_app_exists: bool) -> bool {
    pi_dir(home).exists() || pi_app_exists
}

// Pi Roam reads the shared plugin directory even before a profile is created.
// A Pi.app upgrade can leave only the old pis/ directory on disk.
fn pi_roam(home: &Path, pi_app_exists: bool) -> bool {
    let base = pi_dir(home);
    base.join("server").is_dir()
        || base.join("plugins").is_dir()
        || home.join(".config/pi/skills").is_dir()
        || (pi_app_exists
            && Path::new("/Applications/Pi.app/Contents/Resources/runtime/pi-roam").is_dir())
}

pub(crate) fn is_pi_detected(home: &Path, pi_app_exists: bool) -> bool {
    has_pi_desktop(home, pi_app_exists) || home.join(".pi").exists()
}

pub(crate) fn pi_skill_dir(home: &Path, pi_app_exists: bool) -> PathBuf {
    if pi_roam(home, pi_app_exists) {
        // Agent files use the machine's home, including on XDG systems.
        home.join(".config/pi/skills/devreaper")
    } else if has_pi_desktop(home, pi_app_exists) {
        home.join(".pi/p4/skills/devreaper")
    } else {
        home.join(".pi/agent/skills/devreaper")
    }
}

pub(crate) fn pi_skill_file(home: &Path, pi_app_exists: bool) -> PathBuf {
    pi_skill_dir(home, pi_app_exists).join("SKILL.md")
}

// Explicitly supplied homes (e.g. setup previews) never inherit a different
// user's client configuration directory.
fn override_dir(home: &Path, key: &str) -> Option<PathBuf> {
    if home != home_dir() {
        return None;
    }
    std::env::var_os(key).map(PathBuf::from).filter(|dir| dir.is_absolute())
}

pub(crate) fn grok_dir(home: &Path) -> PathBuf {
    override_dir(home, "GROK_HOME").unwrap_or_else(|| home.join(".grok"))
}

pub(crate) fn muse_dir(home: &Path) -> PathBuf {
    override_dir(home, "XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config")).join("muse")
}

fn resolve_targets(home: &Path, raw: &str) -> Result<Vec<&'static str>, String> {
    resolve_targets_with_pi_app(home, raw, has_pi_app())
}

pub(crate) fn resolve_targets_with_pi_app(
    home: &Path,
    raw: &str,
    pi_app_exists: bool,
) -> Result<Vec<&'static str>, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "all" | "auto" | "" => {
            let mut list = Vec::new();
            if home.join(".gemini").exists() {
                list.push("antigravity");
            }
            if home.join(".claude").exists() || home.join(".claude.json").exists() {
                list.push("claude");
            }
            if home.join(".codex").exists() {
                list.push("codex");
            }
            if home.join(".cursor").exists() {
                list.push("cursor");
            }
            if grok_dir(home).is_dir() {
                list.push("grok");
            }
            if muse_dir(home).is_dir() {
                list.push("muse");
            }
            if opencode_dir(home).exists() {
                list.push("opencode");
            }
            if is_pi_detected(home, pi_app_exists) {
                list.push("pi");
            }
            if dsh_dir(home).is_dir() {
                list.push("dsh");
            }
            if list.is_empty() || home.join(".agents").exists() {
                list.push("agents");
            }
            Ok(list)
        }
        "antigravity" | "agy" => Ok(vec!["antigravity"]),
        "claude" | "claude-code" => Ok(vec!["claude"]),
        "codex" => Ok(vec!["codex"]),
        "cursor" => Ok(vec!["cursor"]),
        "grok" | "grok-build" => Ok(vec!["grok"]),
        "muse" | "muse-code" => Ok(vec!["muse"]),
        "opencode" => Ok(vec!["opencode"]),
        "pi" => Ok(vec!["pi"]),
        "dsh" => Ok(vec!["dsh"]),
        "agents" => Ok(vec!["agents"]),
        other => Err(if is_zh() {
            format!("未知 Agent 目标：{other}（支持 all/claude/codex/cursor/grok/muse/opencode/antigravity/pi/dsh/agents）")
        } else {
            format!("Unknown agent target: {other} (expected all/claude/codex/cursor/grok/muse/opencode/antigravity/pi/dsh/agents)")
        }),
    }
}

fn skill_file_for_agent(home: &Path, agent: &str) -> PathBuf {
    match agent {
        "antigravity" => {
            let plugin_skill = home.join(".gemini/config/plugins/devreaper/skills/devreaper/SKILL.md");
            if home.join(".gemini/config/plugins/devreaper").exists() {
                plugin_skill
            } else {
                home.join(".gemini/config/skills/devreaper/SKILL.md")
            }
        }
        "claude" => home.join(".claude/skills/devreaper/SKILL.md"),
        "codex" => home.join(".codex/skills/devreaper/SKILL.md"),
        "cursor" => home.join(".cursor/skills/devreaper/SKILL.md"),
        "grok" => grok_dir(home).join("skills/devreaper/SKILL.md"),
        "muse" => muse_dir(home).join("skills/devreaper/SKILL.md"),
        "opencode" => opencode_dir(home).join("skills/devreaper/SKILL.md"),
        "pi" => pi_skill_file(home, has_pi_app()),
        "dsh" => dsh_dir(home).join("skills/devreaper/SKILL.md"),
        _ => home.join(".agents/skills/devreaper/SKILL.md"),
    }
}

fn apply_skill_for_agent(
    home: &Path,
    agent: &str,
    dry_run: bool,
    uninstall: bool,
) -> SetupChangeItem {
    let dest = skill_file_for_agent(home, agent);
    let path_str = dest.display().to_string();
    let short_path = shorten_home(&dest);

    if uninstall {
        if agent == "antigravity" && home.join(".gemini/config/plugins/devreaper").exists() {
            return SetupChangeItem {
                agent: agent.to_string(),
                component: "skill".to_string(),
                path: path_str,
                short_path,
                status: "unchanged".to_string(),
                detail: msg(
                    "由 Antigravity 插件托管，请在插件管理器中启停",
                    "Managed by Antigravity plugin — toggle it in Plugins Manager",
                ),
            };
        }
        if !dest.exists() {
            return SetupChangeItem {
                agent: agent.to_string(),
                component: "skill".to_string(),
                path: path_str,
                short_path,
                status: "unchanged".to_string(),
                detail: msg("Skill 未安装，无需移除", "Skill not installed"),
            };
        }
        if dry_run {
            return SetupChangeItem {
                agent: agent.to_string(),
                component: "skill".to_string(),
                path: path_str,
                short_path,
                status: "would_remove".to_string(),
                detail: msg("将移除 SKILL.md", "Would remove SKILL.md"),
            };
        }
        return match fs::remove_file(&dest) {
            Ok(()) => {
                if let Some(parent) = dest.parent() {
                    let _ = fs::remove_dir(parent);
                }
                SetupChangeItem {
                    agent: agent.to_string(),
                    component: "skill".to_string(),
                    path: path_str,
                    short_path,
                    status: "removed".to_string(),
                    detail: msg("已移除 SKILL.md", "Removed SKILL.md"),
                }
            }
            Err(e) => SetupChangeItem {
                agent: agent.to_string(),
                component: "skill".to_string(),
                path: path_str,
                short_path,
                status: "error".to_string(),
                detail: e.to_string(),
            },
        };
    }

    let content = crate::cli::EMBEDDED_SKILL_MD;
    if let Ok(existing) = fs::read_to_string(&dest)
        && existing.trim() == content.trim()
    {
        return SetupChangeItem {
            agent: agent.to_string(),
            component: "skill".to_string(),
            path: path_str,
            short_path,
            status: "unchanged".to_string(),
            detail: msg("Skill 已是最新版本", "Skill already up to date"),
        };
    }
    if dry_run {
        return SetupChangeItem {
            agent: agent.to_string(),
            component: "skill".to_string(),
            path: path_str,
            short_path,
            status: "would_update".to_string(),
            detail: msg("将写入内置 SKILL.md", "Would write built-in SKILL.md"),
        };
    }
    match write_file_atomic(&dest, content, true) {
        Ok(()) => SetupChangeItem {
            agent: agent.to_string(),
            component: "skill".to_string(),
            path: path_str,
            short_path,
            status: "updated".to_string(),
            detail: msg("已安装/更新 SKILL.md", "Installed/updated SKILL.md"),
        },
        Err(e) => SetupChangeItem {
            agent: agent.to_string(),
            component: "skill".to_string(),
            path: path_str,
            short_path,
            status: "error".to_string(),
            detail: e,
        },
    }
}

fn apply_mcp_for_agent(
    home: &Path,
    binary_path: &str,
    agent: &str,
    dry_run: bool,
    uninstall: bool,
) -> Option<SetupChangeItem> {
    match agent {
        "claude" => {
            let path = home.join(".claude.json");
            Some(apply_json_mcp_servers(&path, agent, binary_path, dry_run, uninstall))
        }
        "cursor" => {
            let path = home.join(".cursor/mcp.json");
            Some(apply_json_mcp_servers(&path, agent, binary_path, dry_run, uninstall))
        }
        "opencode" => {
            let path = opencode_dir(home).join("opencode.json");
            Some(apply_opencode_mcp(&path, agent, binary_path, dry_run, uninstall))
        }
        "muse" => {
            let path = muse_dir(home).join("settings.json");
            Some(apply_json_mcp_servers(&path, agent, binary_path, dry_run, uninstall))
        }
        "codex" | "grok" => {
            let dir = if agent == "grok" { grok_dir(home) } else { home.join(".codex") };
            let path = dir.join("config.toml");
            Some(apply_toml_mcp(&path, agent, binary_path, dry_run, uninstall))
        }
        "antigravity" => {
            let plugin_mcp = home.join(".gemini/config/plugins/devreaper/mcp_config.json");
            if plugin_mcp.is_file() {
                return Some(SetupChangeItem {
                    agent: agent.to_string(),
                    component: "mcp".to_string(),
                    path: plugin_mcp.display().to_string(),
                    short_path: shorten_home(&plugin_mcp),
                    status: "unchanged".to_string(),
                    detail: msg("已由 Antigravity 插件托管 MCP", "Managed by Antigravity plugin"),
                });
            }
            let path = home.join(".gemini/antigravity/mcp_config.json");
            Some(apply_json_mcp_servers(&path, agent, binary_path, dry_run, uninstall))
        }
        _ => None,
    }
}

fn apply_hooks_for_agent(
    home: &Path,
    binary_path: &str,
    agent: &str,
    dry_run: bool,
    uninstall: bool,
) -> Option<SetupChangeItem> {
    match agent {
        "codex" | "grok" | "muse" | "cursor" => {
            Some(hooks::setup(home, agent, binary_path, dry_run, uninstall))
        }
        "claude" => {
            let path = home.join(".claude/settings.json");
            Some(apply_claude_hooks(&path, binary_path, dry_run, uninstall))
        }
        "antigravity" => {
            let plugin_hooks = home.join(".gemini/config/plugins/devreaper/hooks.json");
            if plugin_hooks.is_file() {
                return Some(SetupChangeItem {
                    agent: agent.to_string(),
                    component: "hooks".to_string(),
                    path: plugin_hooks.display().to_string(),
                    short_path: shorten_home(&plugin_hooks),
                    status: "unchanged".to_string(),
                    detail: msg("已由 Antigravity 插件托管 Hook", "Managed by Antigravity plugin"),
                });
            }
            None
        }
        _ => None,
    }
}

fn apply_json_mcp_servers(
    path: &Path,
    agent: &str,
    binary_path: &str,
    dry_run: bool,
    uninstall: bool,
) -> SetupChangeItem {
    let path_str = path.display().to_string();
    let short_path = shorten_home(path);
    let mut root = match read_json_object(path) {
        Ok(v) => v,
        Err(e) => {
            return SetupChangeItem {
                agent: agent.to_string(),
                component: "mcp".to_string(),
                path: path_str,
                short_path,
                status: "error".to_string(),
                detail: e,
            };
        }
    };

    // Muse accepts one of two equivalent keys. Preserve the spelling it already uses.
    let key = if agent == "muse" && root.contains_key("mcp_servers") {
        "mcp_servers"
    } else {
        "mcpServers"
    };
    if root.get(key).is_some_and(|v| !v.is_object())
        || (key == "mcp_servers" && root.contains_key("mcpServers"))
    {
        return SetupChangeItem {
            agent: agent.to_string(), component: "mcp".into(), path: path_str, short_path,
            status: "error".into(),
            detail: msg("MCP 配置格式不明确，已保留原文件。", "Invalid or ambiguous MCP configuration. Original file unchanged."),
        };
    }

    if uninstall {
        let removed = root
            .get_mut(key)
            .and_then(|v| v.as_object_mut())
            .and_then(|m| m.remove("devreaper"))
            .is_some();
        if !removed {
            return SetupChangeItem {
                agent: agent.to_string(),
                component: "mcp".to_string(),
                path: path_str,
                short_path,
                status: "unchanged".to_string(),
                detail: msg("未配置 devreaper MCP", "devreaper MCP not configured"),
            };
        }
        if dry_run {
            return SetupChangeItem {
                agent: agent.to_string(),
                component: "mcp".to_string(),
                path: path_str,
                short_path,
                status: "would_remove".to_string(),
                detail: msg("将移除 mcpServers.devreaper", "Would remove mcpServers.devreaper"),
            };
        }
        return finish_json_write(path, agent, "mcp", &Value::Object(root), true);
    }

    let mut desired = root.get(key).and_then(|m| m.get("devreaper"))
        .filter(|v| v.is_object()).cloned().unwrap_or_else(|| json!({}));
    desired["command"] = json!(binary_path);
    desired["args"] = json!(["mcp"]);
    if agent == "muse" {
        if desired.get("type").is_none() && desired.get("transport").is_none() {
            desired["type"] = json!("stdio");
        }
        if desired["enabled"] == false {
            desired["enabled"] = json!(true);
        }
        root.entry("schema_version").or_insert(json!(1));
    }
    let already_same = root
        .get(key)
        .and_then(|v| v.get("devreaper"))
        .is_some_and(|v| v == &desired);
    if already_same {
        return SetupChangeItem {
            agent: agent.to_string(),
            component: "mcp".to_string(),
            path: path_str,
            short_path,
            status: "unchanged".to_string(),
            detail: msg("MCP 配置已是最新", "MCP config already up to date"),
        };
    }
    if dry_run {
        return SetupChangeItem {
            agent: agent.to_string(),
            component: "mcp".to_string(),
            path: path_str,
            short_path,
            status: "would_update".to_string(),
            detail: msg("将写入 mcpServers.devreaper", "Would merge mcpServers.devreaper"),
        };
    }

    let servers = root
        .entry(key.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if let Some(obj) = servers.as_object_mut() {
        obj.insert("devreaper".to_string(), desired);
    }
    finish_json_write(path, agent, "mcp", &Value::Object(root), false)
}

fn apply_opencode_mcp(
    path: &Path,
    agent: &str,
    binary_path: &str,
    dry_run: bool,
    uninstall: bool,
) -> SetupChangeItem {
    let path_str = path.display().to_string();
    let short_path = shorten_home(path);
    let mut root = match read_json_object(path) {
        Ok(v) => v,
        Err(e) => {
            return SetupChangeItem {
                agent: agent.to_string(),
                component: "mcp".to_string(),
                path: path_str,
                short_path,
                status: "error".to_string(),
                detail: e,
            };
        }
    };

    if uninstall {
        let removed = root
            .get_mut("mcp")
            .and_then(|v| v.as_object_mut())
            .and_then(|m| m.remove("devreaper"))
            .is_some();
        if !removed {
            return SetupChangeItem {
                agent: agent.to_string(),
                component: "mcp".to_string(),
                path: path_str,
                short_path,
                status: "unchanged".to_string(),
                detail: msg("未配置 devreaper MCP", "devreaper MCP not configured"),
            };
        }
        if dry_run {
            return SetupChangeItem {
                agent: agent.to_string(),
                component: "mcp".to_string(),
                path: path_str,
                short_path,
                status: "would_remove".to_string(),
                detail: msg("将移除 mcp.devreaper", "Would remove mcp.devreaper"),
            };
        }
        return finish_json_write(path, agent, "mcp", &Value::Object(root), true);
    }

    let desired = json!({
        "type": "local",
        "command": [binary_path, "mcp"],
        "enabled": true
    });
    let already_same = root
        .get("mcp")
        .and_then(|v| v.get("devreaper"))
        .is_some_and(|v| v == &desired);
    if already_same {
        return SetupChangeItem {
            agent: agent.to_string(),
            component: "mcp".to_string(),
            path: path_str,
            short_path,
            status: "unchanged".to_string(),
            detail: msg("MCP 配置已是最新", "MCP config already up to date"),
        };
    }
    if dry_run {
        return SetupChangeItem {
            agent: agent.to_string(),
            component: "mcp".to_string(),
            path: path_str,
            short_path,
            status: "would_update".to_string(),
            detail: msg("将写入 mcp.devreaper", "Would merge mcp.devreaper"),
        };
    }

    let mcp = root
        .entry("mcp".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !mcp.is_object() {
        *mcp = Value::Object(Map::new());
    }
    if let Some(obj) = mcp.as_object_mut() {
        obj.insert("devreaper".to_string(), desired);
    }
    finish_json_write(path, agent, "mcp", &Value::Object(root), false)
}

fn apply_toml_mcp(
    path: &Path,
    agent: &str,
    binary_path: &str,
    dry_run: bool,
    uninstall: bool,
) -> SetupChangeItem {
    let report = |status: &str, detail: String| SetupChangeItem {
        agent: agent.into(),
        component: "mcp".into(),
        path: path.display().to_string(),
        short_path: shorten_home(path),
        status: status.into(),
        detail,
    };
    let raw = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return report("error", e.to_string()),
    };
    // A bracket on its own line can be a value inside an array or multiline
    // string. Edit the parsed table, preserving comments and unrelated settings.
    let mut doc = match raw.parse::<toml_edit::DocumentMut>() {
        Ok(doc) => doc,
        Err(e) => return report("error", format!("Invalid TOML: {}", e.message())),
    };
    let current = doc.get("mcp_servers").and_then(|servers| servers.get("devreaper"));
    if uninstall {
        if current.is_none() {
            return report("unchanged", msg("未配置 DevReaper MCP", "No DevReaper MCP entry"));
        }
        if let Some(servers) = doc.get_mut("mcp_servers").and_then(|s| s.as_table_like_mut()) {
            servers.remove("devreaper");
        }
    } else {
        if doc.get("mcp_servers").is_some_and(|s| !s.is_table_like())
            || current.is_some_and(|s| !s.is_table_like() || s.get("url").is_some())
        {
            return report("error", msg("MCP 配置冲突，原文件未修改。", "Conflicting MCP entry. File unchanged."));
        }
        if current.is_some_and(|s| {
            s.get("command").and_then(|v| v.as_str()) == Some(binary_path)
                && s.get("args").and_then(|a| a.as_array()).is_some_and(|args|
                    args.len() == 1 && args.get(0).and_then(|v| v.as_str()) == Some("mcp"))
        }) {
            return report("unchanged", msg("MCP 配置已是最新", "MCP config already up to date"));
        }
        if doc.get("mcp_servers").is_none() {
            let mut table = toml_edit::Table::new();
            table.set_implicit(true);
            doc["mcp_servers"] = toml_edit::Item::Table(table);
        }
        if let Some(servers) = doc["mcp_servers"].as_table_mut()
            && !servers.contains_key("devreaper")
        {
            servers.insert("devreaper", toml_edit::Item::Table(toml_edit::Table::new()));
        }
        let mut args = toml_edit::Array::new();
        args.push("mcp");
        doc["mcp_servers"]["devreaper"]["command"] = toml_edit::value(binary_path);
        doc["mcp_servers"]["devreaper"]["args"] = toml_edit::value(args);
    }
    let next = doc.to_string();
    if toml::from_str::<toml::Value>(&next).is_err() {
        return report("error", msg("无法安全合并 TOML，原文件未修改。", "Cannot merge TOML safely. File unchanged."));
    }
    if dry_run {
        return if uninstall {
            report("would_remove", msg("将移除 [mcp_servers.devreaper]", "Would remove [mcp_servers.devreaper]"))
        } else {
            report("would_update", msg("将写入 [mcp_servers.devreaper]", "Would write [mcp_servers.devreaper]"))
        };
    }
    if let Err(e) = write_file_atomic(path, &next, true) {
        return report("error", e);
    }
    if uninstall {
        report("removed", msg("已移除 [mcp_servers.devreaper]", "Removed [mcp_servers.devreaper]"))
    } else {
        report("updated", msg("已写入 [mcp_servers.devreaper]", "Configured [mcp_servers.devreaper]"))
    }
}

fn apply_claude_hooks(
    path: &Path,
    binary_path: &str,
    dry_run: bool,
    uninstall: bool,
) -> SetupChangeItem {
    let path_str = path.display().to_string();
    let short_path = shorten_home(path);
    let mut root = match read_json_object(path) {
        Ok(v) => v,
        Err(e) => {
            return SetupChangeItem {
                agent: "claude".to_string(),
                component: "hooks".to_string(),
                path: path_str,
                short_path,
                status: "error".to_string(),
                detail: e,
            };
        }
    };

    let cmd = format!("\"{binary_path}\" hook --format claude");
    let specs: &[(&str, Option<&str>)] = &[
        ("SessionStart", None),
        ("PreToolUse", Some("Bash|Write|Edit")),
        ("PostToolUse", Some("Bash|Write|Edit")),
    ];

    let before_snapshot = Value::Object(root.clone());

    if uninstall {
        if let Some(hooks_obj) = root.get_mut("hooks").and_then(|v| v.as_object_mut()) {
            for (event, _) in specs {
                if let Some(arr) = hooks_obj.get_mut(*event).and_then(|v| v.as_array_mut()) {
                    arr.retain(|entry| !claude_hook_entry_is_devreaper(entry));
                }
            }
        }
        let changed = Value::Object(root.clone()) != before_snapshot;
        if !changed {
            return SetupChangeItem {
                agent: "claude".to_string(),
                component: "hooks".to_string(),
                path: path_str,
                short_path,
                status: "unchanged".to_string(),
                detail: msg("未配置 Claude Code Hook", "Claude Code hooks not configured"),
            };
        }
        if dry_run {
            return SetupChangeItem {
                agent: "claude".to_string(),
                component: "hooks".to_string(),
                path: path_str,
                short_path,
                status: "would_remove".to_string(),
                detail: msg("将移除 Claude Code devreaper Hook", "Would remove devreaper hooks"),
            };
        }
        return finish_json_write(path, "claude", "hooks", &Value::Object(root), true);
    }

    let hooks_val = root
        .entry("hooks".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !hooks_val.is_object() {
        *hooks_val = Value::Object(Map::new());
    }
    if let Some(hooks_obj) = hooks_val.as_object_mut() {
        for (event, matcher) in specs {
            let entry_arr = hooks_obj
                .entry((*event).to_string())
                .or_insert_with(|| Value::Array(Vec::new()));
            if !entry_arr.is_array() {
                *entry_arr = Value::Array(Vec::new());
            }
            if let Some(arr) = entry_arr.as_array_mut() {
                arr.retain(|entry| !claude_hook_entry_is_devreaper(entry));
                let mut item = Map::new();
                if let Some(m) = matcher {
                    item.insert("matcher".to_string(), Value::String((*m).to_string()));
                }
                item.insert(
                    "hooks".to_string(),
                    json!([
                        {
                            "type": "command",
                            "command": cmd,
                            "timeout": 10
                        }
                    ]),
                );
                arr.push(Value::Object(item));
            }
        }
    }

    let changed = Value::Object(root.clone()) != before_snapshot;
    if !changed {
        return SetupChangeItem {
            agent: "claude".to_string(),
            component: "hooks".to_string(),
            path: path_str,
            short_path,
            status: "unchanged".to_string(),
            detail: msg("Claude Code Hook 已是最新", "Claude Code hooks already up to date"),
        };
    }
    if dry_run {
        return SetupChangeItem {
            agent: "claude".to_string(),
            component: "hooks".to_string(),
            path: path_str,
            short_path,
            status: "would_update".to_string(),
            detail: msg(
                "将合并 SessionStart / PreToolUse / PostToolUse Hook",
                "Would merge SessionStart / PreToolUse / PostToolUse hooks",
            ),
        };
    }
    finish_json_write(path, "claude", "hooks", &Value::Object(root), false)
}

pub(crate) fn claude_hook_entry_is_devreaper(entry: &Value) -> bool {
    entry
        .get("hooks")
        .and_then(|v| v.as_array())
        .is_some_and(|arr| {
            arr.iter().any(|h| {
                h.get("command")
                    .and_then(|c| c.as_str())
                    .is_some_and(is_devreaper_hook_cmd)
            })
        })
}

fn is_devreaper_hook_cmd(cmd: &str) -> bool {
    let lower = cmd.to_ascii_lowercase();
    lower.contains("devreaper") && lower.contains("hook")
}

fn read_json_object(path: &Path) -> Result<Map<String, Value>, String> {
    if !path.exists() {
        return Ok(Map::new());
    }
    let raw = fs::read_to_string(path).map_err(|e| format!("读取失败: {e}"))?;
    if raw.trim().is_empty() {
        return Ok(Map::new());
    }
    let val: Value =
        serde_json::from_str(&raw).map_err(|e| format!("JSON 解析失败 ({}): {e}", path.display()))?;
    val.as_object()
        .cloned()
        .ok_or_else(|| format!("根节点不是 JSON 对象: {}", path.display()))
}

fn finish_json_write(
    path: &Path,
    agent: &str,
    component: &str,
    val: &Value,
    removed: bool,
) -> SetupChangeItem {
    let path_str = path.display().to_string();
    let short_path = shorten_home(path);
    let body = match serde_json::to_string_pretty(val) {
        Ok(mut s) => {
            s.push('\n');
            s
        }
        Err(e) => {
            return SetupChangeItem {
                agent: agent.to_string(),
                component: component.to_string(),
                path: path_str,
                short_path,
                status: "error".to_string(),
                detail: e.to_string(),
            };
        }
    };

    match write_file_atomic(path, &body, true) {
        Ok(()) => SetupChangeItem {
            agent: agent.to_string(),
            component: component.to_string(),
            path: path_str,
            short_path,
            status: if removed { "removed" } else { "updated" }.to_string(),
            detail: if removed {
                msg("已安全移除 devreaper 配置", "Removed devreaper config")
            } else {
                msg("已安全合并配置（保留原有项）", "Merged config safely")
            },
        },
        Err(e) => SetupChangeItem {
            agent: agent.to_string(),
            component: component.to_string(),
            path: path_str,
            short_path,
            status: "error".to_string(),
            detail: e,
        },
    }
}

fn write_file_atomic(path: &Path, content: &str, backup_existing: bool) -> Result<(), String> {
    use std::io::Write;
    let parent = path.parent().ok_or("Missing configuration directory")?;
    fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    if backup_existing && path.is_file() {
        let mut bak = path.as_os_str().to_owned();
        bak.push(".devreaper.bak");
        let bak = PathBuf::from(bak);
        if !bak.exists() {
            let mut backup = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
            let mut original = fs::File::open(path).map_err(|e| e.to_string())?;
            std::io::copy(&mut original, &mut backup).map_err(|e| e.to_string())?;
            backup.persist_noclobber(&bak).map_err(|e| format!("备份失败: {e}"))?;
        }
    }
    // A combined settings file can contain other clients' credentials.
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    tmp.write_all(content.as_bytes()).map_err(|e| format!("写入临时文件失败: {e}"))?;
    if let Ok(original) = fs::metadata(path) {
        tmp.as_file().set_permissions(original.permissions()).map_err(|e| e.to_string())?;
    }
    tmp.persist(path).map_err(|e| format!("原子替换文件失败: {e}"))?;
    Ok(())
}

fn msg(zh: &str, en: &str) -> String {
    if is_zh() {
        zh.to_string()
    } else {
        en.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_targets_includes_pi_when_desktop_app_present() {
        let tmp = tempfile::tempdir().unwrap();
        let targets_without = resolve_targets_with_pi_app(tmp.path(), "all", false).unwrap();
        assert!(!targets_without.contains(&"pi"));
        assert!(targets_without.contains(&"agents"));

        let targets_with = resolve_targets_with_pi_app(tmp.path(), "all", true).unwrap();
        assert!(targets_with.contains(&"pi"));
    }
}
