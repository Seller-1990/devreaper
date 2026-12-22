use crate::cleaner::archive::ArchiveSourceInfo;
use crate::cleaner::safety::validate_safe_target;
use crate::config::Config;
use crate::domain::{
    CleanItem, CleanMode, CleanPlan, CleanTargetKind, EnvEntry, SkipEntry, TmpDisposition,
    TmpEntry, stable_path_id,
};
use crate::i18n::tr;

pub fn plan_from_envs(
    envs: &[&EnvEntry],
    mode: CleanMode,
    backup_deps: bool,
    config: &Config,
) -> CleanPlan {
    let mut items = Vec::new();
    let mut skipped = Vec::new();

    for env in envs {
        if env.is_locked() {
            skipped.push(SkipEntry {
                path: env.path.clone(),
                name: env.name.clone(),
                reason: if env.status == crate::domain::EnvStatus::ReadOnly {
                    tr(
                        "仅统计占用，无法确认整个目录均可重建",
                        "Inventory only. The entire directory may not be regenerable.",
                    )
                    .into()
                } else {
                    tr(
                        "环境正在运行或被定时任务锁定",
                        "Environment is running or referenced by a scheduled task",
                    )
                    .to_string()
                },
            });
            continue;
        }
        if let Err(err) = validate_safe_target(&env.path, config) {
            skipped.push(SkipEntry {
                path: env.path.clone(),
                name: env.name.clone(),
                reason: err,
            });
            continue;
        }
        items.push(CleanItem {
            id: env.id.clone(),
            kind: CleanTargetKind::Env,
            name: env.name.clone(),
            path: env.path.clone(),
            size_bytes: env.size_bytes,
            reason: env
                .reasons
                .first()
                .cloned()
                .unwrap_or_else(|| env.status.label().to_string()),
            needs_dep_backup: env.kind.is_python() && !env.reconstruct.has_manifest,
        });
    }

    let selected: std::collections::HashSet<_> = items
        .iter()
        .filter(|item| item.path.ends_with("node_modules"))
        .map(|item| item.path.clone())
        .collect();
    items.retain(|item| !item.path.parent().is_some_and(|p| selected.contains(p)));

    CleanPlan {
        mode,
        backup_deps,
        items,
        skipped,
    }
}

pub fn plan_from_tmp_entries(
    entries: &[&TmpEntry],
    mode: CleanMode,
    allow_keep_latest_manual: bool,
    config: &Config,
) -> CleanPlan {
    let mut items = Vec::new();
    let mut skipped = Vec::new();

    for entry in entries {
        if entry.disposition == TmpDisposition::ProtectedSystem {
            skipped.push(SkipEntry {
                path: entry.path.clone(),
                name: entry.name.clone(),
                reason: tr("系统保护白名单", "System protected allowlist").to_string(),
            });
            continue;
        }
        if entry.disposition == TmpDisposition::LockedByProcess {
            skipped.push(SkipEntry {
                path: entry.path.clone(),
                name: entry.name.clone(),
                reason: entry.reason.clone(),
            });
            continue;
        }
        if !allow_keep_latest_manual && !entry.disposition.is_reclaimable() {
            skipped.push(SkipEntry {
                path: entry.path.clone(),
                name: entry.name.clone(),
                reason: entry.reason.clone(),
            });
            continue;
        }
        if let Err(err) = validate_safe_target(&entry.path, config) {
            skipped.push(SkipEntry {
                path: entry.path.clone(),
                name: entry.name.clone(),
                reason: err,
            });
            continue;
        }
        items.push(CleanItem {
            id: entry.id.clone(),
            kind: CleanTargetKind::Tmp,
            name: entry.name.clone(),
            path: entry.path.clone(),
            size_bytes: entry.size_bytes,
            reason: entry.reason.clone(),
            needs_dep_backup: false,
        });
    }

    CleanPlan {
        mode,
        backup_deps: false,
        items,
        skipped,
    }
}

pub fn plan_mixed(
    envs: &[&EnvEntry],
    tmps: &[&TmpEntry],
    mode: CleanMode,
    backup_deps: bool,
    allow_keep_latest_manual: bool,
    config: &Config,
) -> CleanPlan {
    let mut env_plan = plan_from_envs(envs, mode, backup_deps, config);
    let mut tmp_plan = plan_from_tmp_entries(tmps, mode, allow_keep_latest_manual, config);
    env_plan.items.append(&mut tmp_plan.items);
    env_plan.skipped.append(&mut tmp_plan.skipped);
    env_plan
}

/// 为已完成归档的源目录构造安全清理计划（固定先走 24 小时延迟隔离仓，且逐一通过路径安全锁）
pub fn plan_from_archived_sources(
    sources: &[ArchiveSourceInfo],
    archive_id: &str,
    config: &Config,
) -> CleanPlan {
    let mut items = Vec::new();
    let mut skipped = Vec::new();

    for src in sources {
        let name = src
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("archived")
            .to_string();
        if let Err(reason) = validate_safe_target(&src.path, config) {
            skipped.push(SkipEntry {
                path: src.path.clone(),
                name,
                reason,
            });
            continue;
        }
        items.push(CleanItem {
            id: stable_path_id(&src.path),
            kind: CleanTargetKind::Tmp,
            name,
            path: src.path.clone(),
            size_bytes: src.total_bytes,
            reason: format!("archived:{archive_id}"),
            needs_dep_backup: false,
        });
    }

    CleanPlan {
        mode: CleanMode::Quarantine,
        backup_deps: false,
        items,
        skipped,
    }
}
