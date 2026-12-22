use crate::config::{Config, shorten_home};
use crate::domain::{EnvKind, format_bytes};
use crate::i18n::is_zh;
use crate::platform::disk::{list_disks, path_dev_id};
use crate::platform::normalize_for_match;
use crate::scanner::size::measure_path_with_budget;
use crate::session::ledger::scan_workspace_envs_shallow;
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceEnvAdviceItem {
    pub name: String,
    pub path: String,
    pub short_path: String,
    pub kind: String,
    pub size_bytes: u64,
    pub python_version: Option<String>,
    pub activate_hint: Option<String>,
    pub protected: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorktreeEnvItem {
    pub worktree_path: String,
    pub worktree_short: String,
    pub env_name: String,
    pub env_path: String,
    pub kind: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct EnvAdviceReport {
    pub workspace: String,
    pub workspace_short: String,
    pub disk_name: String,
    pub disk_available_bytes: u64,
    pub disk_warning: bool,
    pub detected_manifests: Vec<String>,
    pub workspace_envs: Vec<WorkspaceEnvAdviceItem>,
    pub is_git_worktree: bool,
    pub main_worktree_path: Option<String>,
    pub sibling_worktree_count: usize,
    pub sibling_envs: Vec<WorktreeEnvItem>,
    pub duplicate_worktree_bytes: u64,
    pub recommendations: Vec<String>,
    pub managed_run: crate::task::RunAdvice,
}

/// 面向 AI Agent 的事前环境诊断：检查当前工作区已有环境、Git Worktree 兄弟目录重复构建/依赖与磁盘余量，
/// 在新建 `.venv` / `node_modules` / `target` 前给出可直接执行的复用或共享缓存建议。
pub fn advise_workspace_envs(workspace: &Path, config: &Config) -> EnvAdviceReport {
    let resolved_ws = fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
    let deadline = Instant::now() + Duration::from_millis(1500);

    // 1. 定位工作区所在磁盘与可用空间
    let ws_dev = path_dev_id(&resolved_ws);
    let disks = list_disks();
    let host_disk = disks
        .iter()
        .find(|d| ws_dev != 0 && d.dev_id == ws_dev)
        .or_else(|| disks.iter().find(|d| d.is_primary))
        .or_else(|| disks.first());
    let disk_name = host_disk
        .map(|d| d.name.clone())
        .unwrap_or_else(|| "Disk".to_string());
    let disk_available_bytes = host_disk.map(|d| d.available_bytes).unwrap_or(0);
    let min_free_bytes = (config.guard.low_disk_alert_gb * 1024.0 * 1024.0 * 1024.0) as u64;
    let disk_warning = disk_available_bytes > 0 && disk_available_bytes < min_free_bytes;

    // 2. 检查工作区项目依赖清单
    let detected_manifests = detect_project_manifests(&resolved_ws);

    // 3. 浅层盘点工作区已有环境与构建产物
    let mut workspace_envs = Vec::new();
    for (kind, name, path, _proj) in scan_workspace_envs_shallow(&resolved_ws, config) {
        let size_bytes = measure_path_with_budget(&path, deadline)
            .map(|d| d.bytes)
            .unwrap_or(0);
        let python_version = if kind.is_python() {
            read_pyvenv_version(&path)
        } else {
            None
        };
        let activate_hint = activation_hint(&path, kind);
        workspace_envs.push(WorkspaceEnvAdviceItem {
            name,
            path: path.display().to_string(),
            short_path: shorten_home(&path),
            kind: kind.short_label().to_string(),
            size_bytes,
            python_version,
            activate_hint,
            protected: config.is_protected_env(&path),
        });
    }
    workspace_envs.sort_by_key(|item| std::cmp::Reverse(item.size_bytes));

    // 4. Git Worktree 协同/重复环境检测（零外部进程，纯读 .git 元数据）
    let (is_git_worktree, main_worktree_path, sibling_roots) =
        discover_sibling_worktrees(&resolved_ws);
    let mut sibling_envs = Vec::new();
    let mut duplicate_worktree_bytes = 0u64;
    let ws_kinds: HashSet<&str> = workspace_envs.iter().map(|e| e.kind.as_str()).collect();
    let mut sibling_rust_targets = 0usize;
    let mut sibling_py_venvs = 0usize;
    let mut sibling_node_mods = 0usize;

    for wt in sibling_roots.iter().take(10) {
        for (kind, name, path, _proj) in scan_workspace_envs_shallow(wt, config) {
            let size_bytes = measure_path_with_budget(&path, deadline)
                .map(|d| d.bytes)
                .unwrap_or(0);
            let k_label = kind.short_label();
            if kind == EnvKind::RustTarget {
                sibling_rust_targets += 1;
            } else if kind.is_python() {
                sibling_py_venvs += 1;
            } else if kind == EnvKind::NodeModules {
                sibling_node_mods += 1;
            }
            if ws_kinds.contains(k_label) || size_bytes > 0 {
                duplicate_worktree_bytes = duplicate_worktree_bytes.saturating_add(size_bytes);
            }
            sibling_envs.push(WorktreeEnvItem {
                worktree_path: wt.display().to_string(),
                worktree_short: shorten_home(wt),
                env_name: name,
                env_path: path.display().to_string(),
                kind: k_label.to_string(),
                size_bytes,
            });
        }
    }
    sibling_envs.sort_by_key(|item| std::cmp::Reverse(item.size_bytes));

    // 5. 生成精准可执行建议
    let mut recommendations = Vec::new();
    if disk_warning {
        recommendations.push(if is_zh() {
            format!(
                "磁盘 {} 剩余仅 {}（低于预警红线 {:.0} GiB），安装重型依赖或跑大任务前建议先运行预览清理。",
                disk_name,
                format_bytes(disk_available_bytes),
                config.guard.low_disk_alert_gb
            )
        } else {
            format!(
                "Volume {} only has {} free (below {:.0} GiB threshold); preview and reclaim temp/stale space before heavy installs.",
                disk_name,
                format_bytes(disk_available_bytes),
                config.guard.low_disk_alert_gb
            )
        });
    }

    let existing_py: Vec<&WorkspaceEnvAdviceItem> = workspace_envs
        .iter()
        .filter(|e| matches!(e.kind.as_str(), "venv" | "uv" | "conda" | "poetry" | "pyenv"))
        .collect();
    if let Some(py) = existing_py.first() {
        let ver = py
            .python_version
            .as_deref()
            .map(|v| format!(" Python {v}"))
            .unwrap_or_default();
        recommendations.push(if is_zh() {
            format!(
                "工作区已有 Python 环境 `{}`（{}{}，{}），请直接复用（{}），不要重复新建虚拟环境。",
                py.short_path,
                py.kind,
                ver,
                format_bytes(py.size_bytes),
                py.activate_hint.as_deref().unwrap_or("直接使用其 bin/python")
            )
        } else {
            format!(
                "Workspace already has Python env `{}` ({}{}, {}); reuse it directly ({}) instead of creating a duplicate venv.",
                py.short_path,
                py.kind,
                ver,
                format_bytes(py.size_bytes),
                py.activate_hint.as_deref().unwrap_or("run its bin/python directly")
            )
        });
    } else if detected_manifests
        .iter()
        .any(|m| matches!(m.as_str(), "pyproject.toml" | "requirements.txt"))
    {
        if sibling_py_venvs > 0
            && let Some(sib) = sibling_envs
                .iter()
                .find(|e| matches!(e.kind.as_str(), "venv" | "uv" | "poetry" | "conda"))
        {
            recommendations.push(if is_zh() {
                format!(
                    "同仓库其他 Worktree 已有 Python 环境 `{}`（{}），可优先复用或使用 `uv venv` 共享硬链接缓存以节省空间。",
                    shorten_home(Path::new(&sib.env_path)),
                    format_bytes(sib.size_bytes)
                )
            } else {
                format!(
                    "Sibling git worktree already has Python env `{}` ({}); reuse it or use `uv venv` for hardlink-shared packages.",
                    shorten_home(Path::new(&sib.env_path)),
                    format_bytes(sib.size_bytes)
                )
            });
        } else {
            recommendations.push(if is_zh() {
                "当前工作区尚未创建 Python 环境，推荐使用 `uv venv` + `uv pip install`（共享硬链接缓存，避免重复占盘）。".to_string()
            } else {
                "No Python env exists yet; prefer `uv venv` + `uv pip install` to leverage hardlink caching and save disk space.".to_string()
            });
        }
    }

    if detected_manifests.iter().any(|m| m == "Cargo.toml")
        && (!sibling_roots.is_empty() || sibling_rust_targets > 0)
    {
        let shared_hint = main_worktree_path
            .as_deref()
            .map(|m| format!("{}/target", shorten_home(Path::new(m))))
            .unwrap_or_else(|| "~/.cache/cargo-target".to_string());
        recommendations.push(if is_zh() {
            format!(
                "检测到多 Git Worktree Rust 项目（兄弟 Worktree 共 {} 个 target/），建议设置 `CARGO_TARGET_DIR={shared_hint}` 共享编译产物，避免每个并行 Agent 复制数 GiB 编译缓存。",
                sibling_rust_targets
            )
        } else {
            format!(
                "Multi-worktree Rust repo detected ({} sibling target/ dir(s)); set `CARGO_TARGET_DIR={shared_hint}` to share build artifacts across parallel agents.",
                sibling_rust_targets
            )
        });
    }

    if detected_manifests.iter().any(|m| m == "package.json") && sibling_node_mods > 0 {
        recommendations.push(if is_zh() {
            format!(
                "兄弟 Worktree 已有 {} 份 node_modules，建议使用 `pnpm`（内容寻址硬链接）以减少并行工作树重复占用。",
                sibling_node_mods
            )
        } else {
            format!(
                "Found {} node_modules dir(s) in sibling worktrees; prefer `pnpm` hardlink store to avoid duplicating packages across worktrees.",
                sibling_node_mods
            )
        });
    }

    if recommendations.is_empty() {
        recommendations.push(if is_zh() {
            format!(
                "工作区环境与磁盘状态健康（{} 可用 {}），可按需复用现有环境开展工作。",
                disk_name,
                format_bytes(disk_available_bytes)
            )
        } else {
            format!(
                "Workspace environments and disk headroom look healthy ({} free on {}).",
                format_bytes(disk_available_bytes),
                disk_name
            )
        });
    }

    EnvAdviceReport {
        workspace: resolved_ws.display().to_string(),
        workspace_short: shorten_home(&resolved_ws),
        disk_name,
        disk_available_bytes,
        disk_warning,
        detected_manifests,
        workspace_envs,
        is_git_worktree,
        main_worktree_path,
        sibling_worktree_count: sibling_roots.len(),
        sibling_envs,
        duplicate_worktree_bytes,
        recommendations,
        managed_run: crate::task::advise(&resolved_ws, config),
    }
}

fn detect_project_manifests(dir: &Path) -> Vec<String> {
    const CANDIDATES: &[&str] = &[
        "pyproject.toml",
        "requirements.txt",
        "uv.lock",
        "poetry.lock",
        "package.json",
        "pnpm-lock.yaml",
        "Cargo.toml",
        "go.mod",
        "pom.xml",
        "build.gradle",
        "build.gradle.kts",
        "Podfile",
        "composer.json",
        "Gemfile",
    ];
    CANDIDATES
        .iter()
        .filter(|name| dir.join(name).is_file())
        .map(|name| (*name).to_string())
        .collect()
}

fn read_pyvenv_version(env_dir: &Path) -> Option<String> {
    let cfg = fs::read_to_string(env_dir.join("pyvenv.cfg")).ok()?;
    for line in cfg.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("version")
            && let Some(val) = rest.trim_start().strip_prefix('=')
        {
            let v = val.trim();
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn activation_hint(env_dir: &Path, kind: EnvKind) -> Option<String> {
    if kind.is_python() {
        let win_py = env_dir.join("Scripts").join("python.exe");
        if win_py.exists() {
            return Some(shorten_home(&win_py));
        }
        let py = env_dir.join("bin/python");
        if py.exists() {
            return Some(shorten_home(&py));
        }
        let act = env_dir.join("bin/activate");
        if act.exists() {
            return Some(format!("source {}", shorten_home(&act)));
        }
    }
    None
}

/// 解析 Git Worktree 结构，返回 `(当前是否为 linked worktree, 主仓库路径, 兄弟 worktree 路径列表)`
pub(crate) fn discover_sibling_worktrees(ws: &Path) -> (bool, Option<String>, Vec<PathBuf>) {
    let ws_norm = normalize_for_match(ws);
    let git_entry = ws.join(".git");
    let mut is_linked = false;
    let common_git_dir: Option<PathBuf> = if git_entry.is_file() {
        let raw = fs::read_to_string(&git_entry).unwrap_or_default();
        let gitdir_line = raw
            .lines()
            .find_map(|l| l.trim().strip_prefix("gitdir:"))
            .map(str::trim);
        gitdir_line.and_then(|g| {
            let p = PathBuf::from(g);
            let abs = if p.is_absolute() { p } else { ws.join(p) };
            let canon = fs::canonicalize(&abs).unwrap_or(abs);
            // 形如 `<main>/.git/worktrees/<name>`
            let parent = canon.parent()?;
            if parent.file_name().and_then(|n| n.to_str()) == Some("worktrees") {
                is_linked = true;
                parent.parent().map(Path::to_path_buf)
            } else {
                None
            }
        })
    } else if git_entry.is_dir() && git_entry.join("worktrees").is_dir() {
        Some(git_entry)
    } else {
        None
    };

    let Some(common_git) = common_git_dir else {
        return (false, None, Vec::new());
    };

    let main_repo = common_git.parent().map(|p| {
        fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
    });

    let mut siblings = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    seen.insert(ws_norm);

    if let Some(ref main) = main_repo {
        let m_norm = normalize_for_match(main);
        if main.is_dir() && seen.insert(m_norm) {
            siblings.push(main.clone());
        }
    }

    if let Ok(rd) = fs::read_dir(common_git.join("worktrees")) {
        for entry in rd.flatten() {
            let gd_file = entry.path().join("gitdir");
            if let Ok(raw) = fs::read_to_string(&gd_file) {
                let target_dot_git = PathBuf::from(raw.trim());
                if let Some(wt_root) = target_dot_git.parent()
                    && wt_root.is_dir()
                {
                    let canon = fs::canonicalize(wt_root).unwrap_or_else(|_| wt_root.to_path_buf());
                    let norm = normalize_for_match(&canon);
                    if seen.insert(norm) {
                        siblings.push(canon);
                    }
                }
            }
        }
    }

    let main_str = main_repo.map(|p| p.display().to_string());
    (is_linked, main_str, siblings)
}
