use super::{MIB, RunArgs, TaskRecord, task_dir};
use crate::cleaner::archive::DEFAULT_KEEP_EXTS;
use crate::cleaner::{
    ArchiveCreateOptions, ArchiveManifest, ArchiveStore, QuarantineStore, execute_plan,
    validate_safe_target,
};
use crate::config::Config;
use crate::domain::{
    AuditAction, CleanItem, CleanMode, CleanPlan, CleanTargetKind, QuarantineItem, stable_path_id,
};
use crate::i18n::tr;
use crate::platform::disk::path_dev_id;
use crate::scanner::size::{measure_path, measure_scratch};
use chrono::Utc;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Default, Serialize)]
pub(super) struct Report {
    pub archive_dir: Option<PathBuf>,
    pub quarantine_id: Option<String>,
    pub quarantined_bytes: u64,
    pub freed_bytes: u64,
    pub reason: Option<String>,
}

fn directory_key(meta: &fs::Metadata) -> Option<u64> {
    if !meta.is_dir() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(meta.ino())
    }
    #[cfg(not(unix))]
    {
        let created = meta
            .created()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?;
        u64::try_from(created.as_nanos()).ok()
    }
}

/// Capture before launching the child. Only the private directories created by
/// this run may move. A replacement, a symlink or an extra top-level path vetoes it.
#[derive(PartialEq, Eq)]
pub(super) struct Layout {
    pub root: u64,
    tmp: u64,
    results: u64,
    venv: Option<u64>,
    device: u64,
}

impl Layout {
    pub fn read(path: &Path, temporary_python: bool) -> Option<Self> {
        let device = path_dev_id(path);
        let key = |dir: &Path| {
            if device == 0 || path_dev_id(dir) != device {
                return None;
            }
            directory_key(&fs::symlink_metadata(dir).ok()?)
        };
        let layout = Self {
            root: key(path)?,
            tmp: key(&path.join("tmp"))?,
            results: key(&path.join("results"))?,
            venv: if temporary_python {
                Some(key(&path.join(".venv"))?)
            } else {
                None
            },
            device,
        };
        if fs::read_dir(path).ok()?.count() != 2 + usize::from(temporary_python) {
            return None;
        }
        Some(layout)
    }

    fn owns(&self, root: &Path) -> bool {
        root.parent() == Some(task_dir().as_path())
            && !task_dir().is_symlink()
            && Self::read(root, self.venv.is_some()).as_ref() == Some(self)
    }

    // Keep this receipt in the quarantine record only. The task: prefix also
    // excludes this payload from emergency purges. Older clients fail closed.
    fn scratch_receipt(&self, root: &Path, run: &str) -> Option<(String, u64)> {
        if fs::read_dir(root.join("results")).ok()?.next().is_some() {
            return None;
        }
        let inventory = measure_scratch(root).ok()?;
        let modified = inventory
            .latest_mtime?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos();
        let venv = self.venv.map(|key| key.to_string()).unwrap_or_default();
        let receipt = format!(
            "task:scratch:{run}:{}:{}:{}:{venv}:{}:{}:{modified}",
            self.root, self.tmp, self.results, inventory.file_count, inventory.bytes
        );
        Some((receipt, inventory.bytes))
    }
}

// Preflight before creating an archive or index entry. At completion and
// expiry, also compare every original against its actual archived copy.
fn check_results(results: &Path, manifest: Option<&ArchiveManifest>) -> std::io::Result<u64> {
    let mut dirs = vec![results.to_path_buf()];
    let mut count = 0;
    let mut bytes = 0u64;
    let copies = manifest
        .map(|m| fs::canonicalize(&m.archive_dir))
        .transpose()?
        .map(|dir| dir.join("artifacts/01-results"));
    let invalid = std::io::ErrorKind::InvalidData;
    while let Some(dir) = dirs.pop() {
        if !fs::symlink_metadata(&dir)?.is_dir() {
            return Err(invalid.into());
        }
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            let meta = fs::symlink_metadata(&path)?;
            if meta.is_dir() {
                dirs.push(path);
                continue;
            }
            bytes = bytes.saturating_add(meta.len());
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default();
            if !meta.is_file()
                || meta.len() > 5 * MIB
                || bytes > 50 * MIB
                || !DEFAULT_KEEP_EXTS
                    .iter()
                    .any(|e| e.eq_ignore_ascii_case(ext))
            {
                return Err(invalid.into());
            }
            if let Some(copies) = &copies {
                let copy = copies.join(path.strip_prefix(results).unwrap());
                let stored = fs::symlink_metadata(&copy)?;
                if !stored.is_file()
                    || fs::canonicalize(&copy)? != copy
                    || stored.len() != meta.len()
                    || fs::read(&copy)? != fs::read(&path)?
                {
                    return Err(invalid.into());
                }
            }
            count += 1;
        }
    }
    if manifest
        .is_some_and(|m| count != m.preserved_files.len() || bytes != m.total_preserved_bytes)
    {
        return Err(invalid.into());
    }
    Ok(bytes)
}

fn create_archive(
    results: &Path,
    task: &TaskRecord,
    label: &str,
    report: &mut Report,
) -> Result<Option<ArchiveManifest>, String> {
    let incomplete = tr(
        "部分结果无法归档或校验失败，已保留整个任务目录",
        "Incomplete result archive. Entire task directory retained",
    );
    if check_results(results, None).map_err(|_| incomplete)? == 0 {
        report.reason = Some(
            tr(
                "没有非空成果，未创建归档，已保留现场",
                "No nonempty results. No archive created. Task folder retained.",
            )
            .into(),
        );
        return Ok(None);
    }
    let store = ArchiveStore::default_store();
    let note = format!(
        "{} · {} · {} {}",
        label,
        task.workspace.display(),
        tr("任务峰值", "Peak"),
        crate::domain::format_bytes(task.peak_bytes)
    );
    let mut manifest = store.create_archive(
        ArchiveCreateOptions {
            name: format!("{}-{label}", task.id),
            sources: vec![results.to_path_buf()],
            out_dir: None,
            note,
            summary_markdown: None,
            max_copy_bytes: 5 * MIB,
            max_total_copy_bytes: 50 * MIB,
            extra_extensions: vec![],
        },
        Utc::now(),
    )?;
    report.archive_dir = Some(manifest.archive_dir.clone());
    if check_results(results, Some(&manifest)).map_err(|_| incomplete)? == 0 {
        return Err(incomplete.into());
    }
    manifest.task = Some(task.clone());
    Ok(Some(manifest))
}

pub(super) fn complete(
    root: &Path,
    original: &Layout,
    task: &TaskRecord,
    label: &str,
    args: &RunArgs,
    cfg: &Config,
    report: &mut Report,
) -> Result<(), String> {
    if !original.owns(root) {
        report.reason = Some(
            tr(
                "任务目录发生变化，已保留现场",
                "Task layout changed. Folder retained.",
            )
            .into(),
        );
        return Ok(());
    }
    let mut archive = None;
    let (reason, size_bytes) = if args.scratch_only {
        let Some(receipt) = original.scratch_receipt(root, &task.id) else {
            report.reason = Some(
                tr(
                    "发现意外成果或无法确认临时文件，已保留整个目录",
                    "Unexpected results or unverifiable scratch. Entire folder retained.",
                )
                .into(),
            );
            return Ok(());
        };
        receipt
    } else {
        let Some(manifest) = create_archive(&root.join("results"), task, label, report)? else {
            return Ok(());
        };
        if args.keep {
            ArchiveStore::default_store().write_manifest_and_index(&manifest)?;
            return Ok(());
        }
        let reason = format!("task:{}", manifest.id);
        archive = Some(manifest);
        (reason, measure_path(root).bytes)
    };
    if !original.owns(root) {
        return Err("Task directory changed".into());
    }
    validate_safe_target(root, cfg)?;
    let item = CleanItem {
        id: stable_path_id(root),
        kind: CleanTargetKind::Tmp,
        name: format!("{} · {}", label, task.id),
        path: root.to_path_buf(),
        size_bytes,
        reason,
        needs_dep_backup: false,
    };
    let plan = CleanPlan {
        mode: CleanMode::Quarantine,
        backup_deps: false,
        items: vec![item],
        skipped: vec![],
    };
    // Successful exit replaces the idle heuristic only for this new, private folder.
    // The normal executor still checks the allowlist, process table and open files.
    let outcome = execute_plan(&plan, AuditAction::TaskQuarantine, cfg, 0);
    if let Some(id) = outcome.quarantine_ids.first() {
        report.quarantine_id = Some(id.clone());
        report.quarantined_bytes = outcome.quarantined_bytes;
        if let Some(manifest) = archive.as_mut() {
            ArchiveStore::default_store().record_reaped(
                manifest,
                outcome.quarantined_bytes,
                outcome.quarantine_ids,
            )?;
        }
        report.freed_bytes = QuarantineStore::default_store()
            .purge_expired_tasks()
            .freed_bytes;
    } else if let Some(error) = outcome.errors.first() {
        return Err(error.clone());
    } else {
        report.reason = outcome.skipped_details.first().map(|s| s.reason.clone());
    }
    Ok(())
}

// No global guard installation or broad vault purge. Match a receipt in both
// directions and re-check the actual results even if expiry was a long time ago.
pub(crate) fn expired_and_verified(item: &QuarantineItem) -> bool {
    let Some(id) = item.reason.strip_prefix("task:") else {
        return false;
    };
    if item.original_path.parent() != Some(task_dir().as_path())
        || item.payload_path != Config::quarantine_dir().join("payloads").join(&item.id)
        || item.kind != CleanTargetKind::Tmp
    {
        return false;
    }
    if id.starts_with("scratch:") {
        let Some(run) = item.original_path.file_name().and_then(|s| s.to_str()) else {
            return false;
        };
        let path = &item.payload_path;
        return run.starts_with("run-")
            && Layout::read(path, path.join(".venv").is_dir())
                .and_then(|layout| layout.scratch_receipt(path, run))
                .is_some_and(|(reason, bytes)| item.reason == reason && item.size_bytes == bytes);
    }
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return false;
    }
    let archive_dir = Config::archives_dir().join(id);
    let Some(manifest) = fs::read(archive_dir.join("manifest.json"))
        .ok()
        .and_then(|raw| serde_json::from_slice::<ArchiveManifest>(&raw).ok())
    else {
        return false;
    };
    let Some(key) = fs::symlink_metadata(&item.payload_path)
        .ok()
        .and_then(|m| directory_key(&m))
    else {
        return false;
    };
    manifest.id == id
        && manifest.archive_dir == archive_dir
        && !archive_dir.is_symlink()
        && manifest.task.as_ref().is_some_and(|t| {
            t.directory_key == Some(key)
                && t.id.starts_with("run-")
                && item.original_path.file_name() == Some(t.id.as_ref())
        })
        && manifest.reaped_quarantine_ids == std::slice::from_ref(&item.id)
        && check_results(&item.payload_path.join("results"), Some(&manifest)).is_ok()
}
