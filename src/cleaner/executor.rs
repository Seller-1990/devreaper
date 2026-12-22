use crate::cleaner::audit::append_audit;
use crate::cleaner::backup::backup_python_deps;
use crate::cleaner::quarantine::QuarantineStore;
use crate::cleaner::safety::validate_safe_target;
use crate::config::Config;
use crate::domain::{
    AuditAction, AuditRecord, CleanMode, CleanOutcome, CleanPlan, CleanTargetKind, SkipEntry,
};
use crate::i18n::is_zh;
use crate::platform::open_files::OpenFileSnapshot;
use crate::platform::process::{ProcessSnapshot, ScheduledTaskIndex};
use crate::platform::trash::{move_to_trash, remove_permanent};
use crate::scanner::outputs::{self, is_build_output_name};
use chrono::Utc;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// 5 道防误删管道的最终执行器：执行前毫秒级二次验锁 -> 可选备份 -> 回收 -> 审计落盘
pub fn execute_plan(
    plan: &CleanPlan,
    action: AuditAction,
    config: &Config,
    skip_recent_write_secs: u64,
) -> CleanOutcome {
    execute_plan_with_audit(plan, action, config, skip_recent_write_secs, true)
}

pub fn execute_plan_with_audit(
    plan: &CleanPlan,
    action: AuditAction,
    config: &Config,
    skip_recent_write_secs: u64,
    write_audit: bool,
) -> CleanOutcome {
    execute_on_volume(plan, action, config, skip_recent_write_secs, write_audit, None)
}

pub(crate) fn execute_on_volume(
    plan: &CleanPlan,
    action: AuditAction,
    config: &Config,
    skip_recent_write_secs: u64,
    write_audit: bool,
    volume: Option<&str>,
) -> CleanOutcome {
    execute_with_volume_check(
        plan,
        action,
        config,
        skip_recent_write_secs,
        write_audit,
        |path| volume.is_none_or(|key| crate::platform::disk::volume_matches(path, key)),
    )
}

/// Reuse one fresh process/file snapshot for a reviewed multi-volume plan.
pub(crate) fn execute_with_volume_check(
    plan: &CleanPlan,
    action: AuditAction,
    config: &Config,
    skip_recent_write_secs: u64,
    write_audit: bool,
    volume_ok: impl Fn(&std::path::Path) -> bool,
) -> CleanOutcome {
    let mut outcome = CleanOutcome {
        succeeded: 0,
        succeeded_paths: Vec::new(),
        quarantine_ids: Vec::new(),
        failed: 0,
        skipped_runtime: 0,
        freed_bytes: 0,
        quarantined_bytes: 0,
        backups_created: Vec::new(),
        errors: Vec::new(),
        skipped_details: Vec::new(),
    };

    if plan.items.is_empty() {
        return outcome;
    }

    // 第 3 道安全锁：执行前一次性抓取最新进程 + 打开文件句柄快照
    let fresh_procs = ProcessSnapshot::capture();
    let mut target_paths: Vec<PathBuf> = plan.items.iter().map(|i| i.path.clone()).collect();
    let is_build = |item: &crate::domain::CleanItem| {
        item.kind == CleanTargetKind::Env && is_build_output_name(&item.path)
    };
    let mut projects = std::collections::HashMap::new();
    for item in plan
        .items
        .iter()
        .filter(|item| item.kind == CleanTargetKind::Env)
    {
        if is_build(item) {
            if let Some(output) = outputs::inspect(&item.path) {
                projects.insert(item.path.clone(), (output.project, output.kind));
            }
            if let Some(parent) = item
                .path
                .parent()
                .filter(|dir| dir.ends_with("node_modules"))
            {
                target_paths.push(parent.to_owned());
            }
        } else if item.path.ends_with("node_modules")
            && let Some(parent) = item.path.parent()
        {
            projects.insert(
                item.path.clone(),
                (parent.to_owned(), crate::domain::EnvKind::ViteBuild),
            );
        }
    }
    target_paths.extend(projects.values().map(|(path, _)| path.clone()));
    let scheduled = (!projects.is_empty()).then(ScheduledTaskIndex::collect);
    let fresh_open = OpenFileSnapshot::capture_current_user();
    let open_map = fresh_open.pids_holding_targets(&target_paths);

    let backup_dir = Config::backups_dir();
    let quarantine_store = QuarantineStore::default_store();

    for item in &plan.items {
        // 再次校验路径合法性
        if let Err(reason) = validate_safe_target(&item.path, config) {
            outcome.skipped_runtime += 1;
            outcome.skipped_details.push(SkipEntry {
                path: item.path.clone(),
                name: item.name.clone(),
                reason,
            });
            continue;
        }

        // A preview may have been open while the user started a build or
        // removed its manifest. Recheck the project as well as the output.
        if is_build(item) || projects.contains_key(&item.path) {
            let ready = projects.get(&item.path).is_some_and(|(project, kind)| {
                if is_build(item)
                    && !outputs::verified(&item.path)
                        .is_some_and(|o| &o.project == project && o.kind == *kind)
                {
                    return false;
                }
                if let Some(parent) = item.path.parent().filter(|p| p.ends_with("node_modules"))
                    && (!fresh_procs.matches_dir(parent).is_empty()
                        || open_map.get(parent).is_some_and(|pids| !pids.is_empty())
                        || scheduled
                            .as_ref()
                            .is_some_and(|idx| !idx.references_dir(parent).is_empty()))
                {
                    return false;
                }
                !fresh_procs.build_project_busy(
                    project,
                    *kind,
                    open_map.get(project).map_or(&[], Vec::as_slice),
                )
            }) && scheduled
                .as_ref()
                .is_some_and(|index| index.references_dir(&item.path).is_empty());
            if !ready {
                outcome.skipped_runtime += 1;
                outcome.skipped_details.push(SkipEntry {
                    path: item.path.clone(),
                    name: item.name.clone(),
                    reason: crate::i18n::tr(
                        "构建清单已变更，或项目正被进程或定时任务占用，请重新扫描",
                        "Build manifest changed or project is in use by a process or scheduled task. Rescan first",
                    ).into(),
                });
                continue;
            }
        }

        // 复核运行中进程与文件句柄
        let proc_hits = fresh_procs.matches_dir(&item.path);
        let open_hits = open_map.get(&item.path).cloned().unwrap_or_default();
        if !proc_hits.is_empty() || !open_hits.is_empty() {
            let reason = if is_zh() {
                format!(
                    "执行前二次验锁命中占用（进程: {}, 句柄: {}）",
                    proc_hits.len(),
                    open_hits.len()
                )
            } else {
                format!(
                    "Pre-flight lock check detected activity (procs: {}, open files: {})",
                    proc_hits.len(),
                    open_hits.len()
                )
            };
            outcome.skipped_runtime += 1;
            outcome.skipped_details.push(SkipEntry {
                path: item.path.clone(),
                name: item.name.clone(),
                reason: reason.clone(),
            });
            if write_audit {
                let _ = append_audit(&AuditRecord {
                    timestamp: Utc::now(),
                    action,
                    mode: Some(plan.mode),
                    target_path: Some(item.path.clone()),
                    target_name: item.name.clone(),
                    bytes: item.size_bytes,
                    backup_path: None,
                    status: "skipped_busy".to_string(),
                    message: reason,
                });
            }
            continue;
        }

        // 防止误删刚刚被新任务写入的目录（默认 60 秒竞态保护窗）
        if skip_recent_write_secs > 0
            && let Ok(meta) = fs::symlink_metadata(&item.path)
            && let Ok(mtime) = meta.modified()
            && let Ok(elapsed) = SystemTime::now().duration_since(mtime)
            && elapsed < Duration::from_secs(skip_recent_write_secs)
        {
            let reason = if is_zh() {
                format!("{} 秒前刚有写入变动，已跳过防竞态", elapsed.as_secs())
            } else {
                format!(
                    "Modified {}s ago; skipped to prevent write race",
                    elapsed.as_secs()
                )
            };
            outcome.skipped_runtime += 1;
            outcome.skipped_details.push(SkipEntry {
                path: item.path.clone(),
                name: item.name.clone(),
                reason,
            });
            continue;
        }

        let on_original_volume = |outcome: &mut CleanOutcome| {
            if volume_ok(&item.path) {
                return true;
            }
            outcome.skipped_runtime += 1;
            outcome.skipped_details.push(SkipEntry {
                path: item.path.clone(),
                name: item.name.clone(),
                reason: crate::i18n::tr("磁盘已变化，请重新扫描", "Volume changed. Rescan first.")
                    .into(),
            });
            false
        };
        // 第 4 道安全锁：无依赖清单的 Python 环境自动导出冻结清单
        let mut backup_path = None;
        if plan.backup_deps && item.needs_dep_backup {
            if !on_original_volume(&mut outcome) {
                continue;
            }
            match backup_python_deps(&item.path, &backup_dir, &item.name) {
                Ok(Some(bp)) => {
                    outcome.backups_created.push(bp.clone());
                    backup_path = Some(bp);
                }
                Ok(None) => {}
                Err(e) => {
                    outcome
                        .errors
                        .push(format!("{}: 依赖备份失败({e})，已跳过删除", item.name));
                    outcome.failed += 1;
                    continue;
                }
            }
        }

        // 第 5 道安全锁：执行回收（延迟隔离 / 系统废纸篓 / 彻底释放）并落盘审计
        if !on_original_volume(&mut outcome) {
            continue;
        }
        let res = match plan.mode {
            CleanMode::Quarantine => quarantine_store
                .quarantine_item(item, config.quarantine.retention_hours, Utc::now())
                .map(|record| outcome.quarantine_ids.push(record.id)),
            CleanMode::Trash => move_to_trash(&item.path),
            CleanMode::Permanent => remove_permanent(&item.path),
        };

        match res {
            Ok(()) => {
                outcome.succeeded += 1;
                outcome.succeeded_paths.push(item.path.clone());
                if plan.mode == CleanMode::Quarantine {
                    outcome.quarantined_bytes =
                        outcome.quarantined_bytes.saturating_add(item.size_bytes);
                } else {
                    outcome.freed_bytes = outcome.freed_bytes.saturating_add(item.size_bytes);
                }
                if write_audit {
                    let status = if plan.mode == CleanMode::Quarantine {
                        "quarantined"
                    } else {
                        "ok"
                    };
                    let _ = append_audit(&AuditRecord {
                        timestamp: Utc::now(),
                        action,
                        mode: Some(plan.mode),
                        target_path: Some(item.path.clone()),
                        target_name: item.name.clone(),
                        bytes: item.size_bytes,
                        backup_path,
                        status: status.to_string(),
                        message: item.reason.clone(),
                    });
                }
            }
            Err(err) => {
                outcome.failed += 1;
                outcome.errors.push(format!("{}: {err}", item.name));
                if write_audit {
                    let _ = append_audit(&AuditRecord {
                        timestamp: Utc::now(),
                        action,
                        mode: Some(plan.mode),
                        target_path: Some(item.path.clone()),
                        target_name: item.name.clone(),
                        bytes: item.size_bytes,
                        backup_path,
                        status: "error".to_string(),
                        message: err,
                    });
                }
            }
        }
    }

    outcome
}
