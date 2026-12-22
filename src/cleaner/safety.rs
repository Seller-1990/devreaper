use crate::config::{Config, expand_tilde, home_dir};
use crate::i18n::{is_zh, tr};
use crate::platform::{is_special_file, normalize_for_match};
use crate::scanner::tmp_scanner::configured_tmp_roots;
use std::fs;
use std::path::{Component, Path};

pub(crate) const EXTERNAL_VAULT: &str = ".devreaper-quarantine";

pub(crate) fn in_quarantine(path: &Path) -> bool {
    path.components().any(|c| c.as_os_str().eq_ignore_ascii_case(EXTERNAL_VAULT))
        || path.starts_with(Config::quarantine_dir())
}

/// 5 道安全锁的第 1 道：硬编码禁区 + 路径规范化 + 文件类型护栏
pub fn validate_safe_target(path: &Path, config: &Config) -> Result<(), String> {
    if !path.is_absolute() {
        return Err(tr("拒绝相对路径", "Refused relative path").to_string());
    }

    let meta = fs::symlink_metadata(path).map_err(|_| {
        tr(
            "目标已不存在或无权访问",
            "Target no longer exists or is inaccessible",
        )
        .to_string()
    })?;
    let ft = meta.file_type();
    if ft.is_symlink() {
        return Err(tr(
            "拒绝直接删除符号链接（防软链接逃逸）",
            "Refused symlink deletion (symlink-escape protection)",
        )
        .to_string());
    }
    if is_special_file(&ft) {
        return Err(tr(
            "拒绝删除系统 Socket / 管道 / 设备文件",
            "Refused system socket / FIFO / device file",
        )
        .to_string());
    }

    let norm = normalize_for_match(path);
    let comp_count = norm
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    if comp_count <= 1 {
        return Err(if is_zh() {
            format!("拒绝触碰系统顶层路径: {}", norm.display())
        } else {
            format!("Refused top-level system path: {}", norm.display())
        });
    }

    let forbidden_exact = [
        Path::new("/"),
        Path::new("/System"),
        Path::new("/Applications"),
        Path::new("/Users"),
        Path::new("/home"),
        Path::new("/tmp"),
        Path::new("/var"),
        Path::new("/var/tmp"),
        Path::new("/private"),
        Path::new("/private/tmp"),
        Path::new("/private/var"),
        Path::new("/private/var/tmp"),
        Path::new("/private/var/folders"),
        Path::new("/Library"),
        Path::new("/usr"),
        Path::new("/etc"),
        Path::new("/opt"),
    ];
    for f in forbidden_exact {
        if norm == f {
            return Err(if is_zh() {
                format!("命中系统禁区路径: {}", norm.display())
            } else {
                format!("Protected system path: {}", norm.display())
            });
        }
    }

    #[cfg(windows)]
    {
        let lower = norm.to_string_lossy().to_ascii_lowercase();
        let trimmed = lower.trim_end_matches('\\');
        let sys_drive = std::env::var("SystemDrive")
            .unwrap_or_else(|_| "c:".to_string())
            .to_ascii_lowercase();
        if trimmed == sys_drive
            || trimmed == format!("{sys_drive}\\windows")
            || trimmed.starts_with(&format!("{sys_drive}\\windows\\"))
            || trimmed == format!("{sys_drive}\\program files")
            || trimmed == format!("{sys_drive}\\program files (x86)")
            || trimmed == format!("{sys_drive}\\programdata")
            || trimmed == format!("{sys_drive}\\users")
        {
            return Err(if is_zh() {
                format!("命中 Windows 系统禁区路径: {}", norm.display())
            } else {
                format!("Protected Windows system path: {}", norm.display())
            });
        }
    }

    let home = normalize_for_match(&home_dir());
    let home_protected = [
        home.clone(),
        home.join("Library"),
        home.join("AppData"),
        home.join("Desktop"),
        home.join("Documents"),
        home.join("Downloads"),
        home.join("Pictures"),
        home.join("Movies"),
        home.join("Videos"),
        home.join("Music"),
    ];
    for p in &home_protected {
        let matched = if cfg!(windows) {
            norm.to_string_lossy()
                .eq_ignore_ascii_case(&p.to_string_lossy())
        } else {
            &norm == p
        };
        if matched {
            return Err(if is_zh() {
                format!("命中用户关键目录禁区: {}", norm.display())
            } else {
                format!("Protected user directory: {}", norm.display())
            });
        }
    }

    for root in config.resolved_project_roots() {
        if norm == normalize_for_match(&root) {
            return Err(if is_zh() {
                format!("拒绝删除项目根目录本身: {}", norm.display())
            } else {
                format!("Refused project root directory itself: {}", norm.display())
            });
        }
    }

    let resolved = fs::canonicalize(path).unwrap_or_else(|_| norm.clone());
    if in_quarantine(path) || in_quarantine(&resolved) {
        return Err(tr(
            "隔离仓内容只能通过隔离仓管理",
            "Manage quarantined files only through Quarantine",
        ).into());
    }
    if config.is_protected_env(path)
        || config.scan.protected_env_paths.iter().any(|raw| {
            let p = expand_tilde(raw);
            fs::canonicalize(&p).unwrap_or(p).starts_with(&resolved)
        })
    {
        return Err(if is_zh() {
            format!("命中用户虚拟环境保护白名单: {}", norm.display())
        } else {
            format!("Matched user-protected env allowlist: {}", norm.display())
        });
    }

    if crate::scanner::dev_cache::shared_roots(&home)
        .iter()
        .any(|(p, _)| {
            let root = fs::canonicalize(p).unwrap_or_else(|_| p.clone());
            resolved.starts_with(&root) || root.starts_with(&resolved)
        })
    {
        return Err(tr(
            "共享依赖仓库仅统计占用",
            "Shared dependency stores are inventory only",
        )
        .into());
    }
    if norm.ends_with("node_modules") {
        for name in [".vite", ".vite-temp"] {
            let child = path.join(name);
            if child
                .read_dir()
                .is_ok_and(|mut files| files.next().is_some())
                && crate::scanner::outputs::describe(&child).is_some()
                && crate::scanner::outputs::verified(&child).is_none()
            {
                return Err(tr(
                    "包含无法确认可重建的 Vite 缓存",
                    "Contains an unverified Vite cache",
                )
                .into());
            }
        }
    }

    // 若目标直接位于 /private/tmp 或 $TMPDIR 下，再次检查受保护名称白名单
    for (_, tmp_root) in configured_tmp_roots(config) {
        let norm_root = normalize_for_match(&tmp_root);
        if norm == norm_root {
            return Err(tr("拒绝删除临时目录根本身", "Refused temporary root itself").to_string());
        }
        if norm.parent() == Some(norm_root.as_path())
            && let Some(name) = norm.file_name().and_then(|n| n.to_str())
            && config.is_tmp_protected_name(name)
        {
            return Err(if is_zh() {
                format!("命中临时目录保护白名单: {name}")
            } else {
                format!("Matched protected temp allowlist: {name}")
            });
        }
    }

    Ok(())
}
