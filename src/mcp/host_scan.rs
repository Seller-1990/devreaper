use super::{McpServer, volume_error};
use crate::config::{Config, ScanConfig, TmpConfig, shorten_home};
use crate::domain::{EnvStatus, ProcessHit, TmpDisposition};
use crate::i18n::{Lang, is_zh, tr};
use crate::platform::disk::{list_disks, path_dev_id, volume_key};
use crate::platform::{is_special_file, normalize_for_match};
use crate::scanner::tmp_scanner::{configured_tmp_roots, derive_tmp_group_key};
use crate::scanner::{ScanOptions, run_full_scan_cached};
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

// Send only the identifiers matched by this scan. ProcessHit also contains
// command arguments which must stay local to the scanner.
#[derive(Debug, Serialize)]
struct ScanProcess {
    pid: u32,
    name: String,
}

fn scan_processes(hits: &[ProcessHit]) -> Vec<ScanProcess> {
    let mut processes: Vec<_> = hits
        .iter()
        .map(|hit| ScanProcess {
            pid: hit.pid,
            name: hit.name.clone(),
        })
        .collect();
    processes.sort_unstable_by_key(|p| p.pid);
    processes
}

#[derive(Debug, Serialize)]
struct HostTmpView {
    path: String,
    name: String,
    dev_id: u64,
    root_label: String,
    group_key: String,
    size_bytes: u64,
    file_count: u64,
    modified_at: Option<String>,
    disposition: String,
    busy: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    processes: Vec<ScanProcess>,
    protected: bool,
    matched_pattern: Option<String>,
    deletable: bool,
    reason: String,
}

#[derive(Debug, Serialize)]
struct HostEnvView {
    path: String,
    short_path: String,
    name: String,
    dev_id: u64,
    kind: String,
    project_name: String,
    size_bytes: u64,
    status: EnvStatus,
    status_reason: Option<String>,
    locked: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    processes: Vec<ScanProcess>,
    protected: bool,
    has_manifest: bool,
    manifest_summary: String,
}

#[derive(Debug, Serialize)]
struct HostCacheView {
    category: crate::domain::CacheCategory,
    cleanable_bytes: u64,
    id: String,
    name: String,
    path: String,
    short_path: String,
    dev_id: u64,
    size_bytes: u64,
    cleanable: bool,
    clean_hint: String,
}

#[derive(Debug, Default, Serialize)]
struct HostScanView {
    volumes: BTreeMap<PathBuf, String>,
    scanned_at: String,
    duration_ms: u64,
    tmp_total_bytes: u64,
    tmp_reclaimable_bytes: u64,
    tmp_entries: Vec<HostTmpView>,
    env_total_bytes: u64,
    env_reclaimable_bytes: u64,
    envs: Vec<HostEnvView>,
    cache_total_bytes: u64,
    cache_occupied_bytes: u64,
    cache_cleanable_bytes: u64,
    caches: Vec<HostCacheView>,
}

/// Only an explicitly requested UI preview may reuse this result. Never use it
/// to authorize cleanup, build plans, or answer a model's scan_host request.
pub(super) struct MonitorScan {
    finished: Instant,
    lang: Lang,
    scan: ScanConfig,
    tmp: TmpConfig,
    view: HostScanView,
}

fn mounted_volumes() -> BTreeMap<PathBuf, String> {
    list_disks()
        .into_iter()
        .map(|disk| {
            let key = volume_key(&disk.mount_point);
            (disk.mount_point, key)
        })
        .collect()
}

impl MonitorScan {
    const REUSE_FOR: Duration = Duration::from_secs(30);

    pub(super) fn preview(&self, cfg: &Config, lang: Lang) -> Option<Value> {
        if self.lang != lang
            || self.scan != cfg.scan
            || self.tmp != cfg.tmp
            || self.view.volumes != mounted_volumes()
        {
            return None;
        }
        let mut response = json!({
            "content": [{ "type": "text", "text": "ok" }],
            "structuredContent": self.view
        });
        if self.finished.elapsed() >= Self::REUSE_FOR {
            response["structuredContent"]["refresh_required"] = Value::Bool(true);
        }
        Some(response)
    }
}

impl McpServer {
    pub(super) fn tool_get_host_scan(&mut self, cfg: Config, lang: Lang) -> Value {
        let opts = ScanOptions {
            scan_runtimes: false,
            scan_envs: true,
            scan_tmp: true,
            scan_caches: true,
            check_open_files: true,
        };
        let volumes = mounted_volumes();
        self.shared_caches.sync_volumes(&volumes);
        let report = run_full_scan_cached(&cfg, opts, Some(&self.shared_caches), |_| {});
        if volumes != mounted_volumes() {
            self.monitor_scan = None;
            return volume_error();
        }

        let mut tmp_entries: Vec<HostTmpView> = Vec::new();
        let mut seen_tmp_paths: HashSet<PathBuf> = HashSet::new();
        let mut extra_protected_tmp_bytes = 0u64;

        for group in &report.tmp_groups {
            for e in &group.entries {
                seen_tmp_paths.insert(normalize_for_match(&e.path));
                let matched_pattern = cfg
                    .matching_tmp_protected_pattern(&e.name)
                    .map(str::to_string);
                let protected =
                    e.disposition == TmpDisposition::ProtectedSystem || matched_pattern.is_some();
                let busy =
                    e.disposition == TmpDisposition::LockedByProcess || !e.active_pids.is_empty();
                let disposition = serde_json::to_value(e.disposition)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_else(|| "reclaimable".to_string());
                tmp_entries.push(HostTmpView {
                    path: e.path.display().to_string(),
                    name: e.name.clone(),
                    dev_id: e.dev_id,
                    root_label: e.root.label().to_string(),
                    group_key: e.group_key.clone(),
                    size_bytes: e.size_bytes,
                    file_count: e.file_count,
                    modified_at: e.modified_at.map(|t| t.to_rfc3339()),
                    disposition,
                    busy,
                    processes: scan_processes(&e.active_procs),
                    protected,
                    matched_pattern,
                    deletable: !protected && !busy && e.disposition.is_deletable_manually(),
                    reason: e.reason.clone(),
                });
            }
        }

        // 将用户主动加入保护白名单的 /tmp 条目也以只读受保护状态展示在列表中，避免加白后凭空消失无法移出
        for (root_kind, root_path) in configured_tmp_roots(&cfg) {
            let Ok(rd) = fs::read_dir(&root_path) else {
                continue;
            };
            for item in rd.flatten() {
                let path = item.path();
                let norm = normalize_for_match(&path);
                if seen_tmp_paths.contains(&norm) {
                    continue;
                }
                let name = item.file_name().to_string_lossy().into_owned();
                let Some(pat) = cfg.matching_user_tmp_pattern(&name) else {
                    continue;
                };
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                let ft = meta.file_type();
                if ft.is_symlink() || is_special_file(&ft) {
                    continue;
                }
                seen_tmp_paths.insert(norm);
                let size = self.size_cache.measure(&path);
                extra_protected_tmp_bytes = extra_protected_tmp_bytes.saturating_add(size.bytes);
                let modified_at = size
                    .latest_mtime
                    .or_else(|| meta.modified().ok())
                    .map(DateTime::<Utc>::from);
                let reason = if pat == name {
                    tr(
                        "已加入保护白名单，手动与自动清理均会跳过",
                        "Protected by user allowlist; skipped by manual & auto cleanup",
                    )
                    .to_string()
                } else if is_zh() {
                    format!("命中白名单规则 `{pat}`，手动与自动清理均会跳过")
                } else {
                    format!("Matched allowlist pattern `{pat}`; skipped by manual & auto cleanup")
                };
                tmp_entries.push(HostTmpView {
                    path: path.display().to_string(),
                    name: name.clone(),
                    dev_id: path_dev_id(&path),
                    root_label: root_kind.label().to_string(),
                    group_key: derive_tmp_group_key(&name),
                    size_bytes: size.bytes,
                    file_count: size.file_count,
                    modified_at: modified_at.map(|t| t.to_rfc3339()),
                    disposition: "protected_user".to_string(),
                    busy: false,
                    processes: Vec::new(),
                    protected: true,
                    matched_pattern: Some(pat.to_string()),
                    deletable: false,
                    reason,
                });
            }
        }
        tmp_entries.sort_by_key(|item| std::cmp::Reverse(item.size_bytes));
        // Small files can still belong to a session and count towards cleanup.

        let mut envs: Vec<HostEnvView> = report
            .envs
            .iter()
            .map(|e| {
                let project_name = e
                    .project_dir
                    .as_deref()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| e.name.clone());
                HostEnvView {
                    path: e.path.display().to_string(),
                    short_path: shorten_home(&e.path),
                    name: e.name.clone(),
                    dev_id: e.dev_id,
                    kind: e.kind.short_label().to_string(),
                    project_name,
                    size_bytes: e.size_bytes,
                    status: e.status,
                    status_reason: e.reasons.last().cloned(),
                    locked: e.status == EnvStatus::Running,
                    processes: scan_processes(&e.active_pids),
                    protected: cfg.is_protected_env(&e.path),
                    has_manifest: e.reconstruct.has_manifest,
                    manifest_summary: if e.status == EnvStatus::ReadOnly {
                        e.reconstruct.manifest_files.join(", ")
                    } else {
                        e.reconstruct.summary()
                    },
                }
            })
            .collect();
        // The overview, filters and confirmation list must see the same
        // inventory as the byte totals, including smaller projects.
        envs.sort_by_key(|e| std::cmp::Reverse(e.size_bytes));

        let mut caches: Vec<HostCacheView> = report
            .visible_caches()
            .map(|c| HostCacheView {
                category: c.category,
                cleanable_bytes: c.cleanable_bytes,
                id: c.id.clone(),
                name: c.name.clone(),
                short_path: shorten_home(&c.path),
                path: c.path.display().to_string(),
                dev_id: c.dev_id,
                size_bytes: c.size_bytes,
                cleanable: c.is_cleanable(),
                clean_hint: c.clean_hint.clone(),
            })
            .collect();
        caches.sort_by_key(|c| std::cmp::Reverse(c.size_bytes));

        let view = HostScanView {
            volumes,
            scanned_at: report.generated_at.to_rfc3339(),
            duration_ms: report.duration_ms,
            tmp_total_bytes: report
                .total_tmp_bytes()
                .saturating_add(extra_protected_tmp_bytes),
            tmp_reclaimable_bytes: report.reclaimable_tmp_bytes(),
            tmp_entries,
            env_total_bytes: report.total_env_bytes(),
            env_reclaimable_bytes: report.reclaimable_env_bytes(),
            envs,
            cache_total_bytes: report.total_cache_bytes(),
            cache_occupied_bytes: report.occupied_cache_bytes(),
            cache_cleanable_bytes: report.cleanable_cache_bytes(),
            caches,
        };

        let response = json!({
            "content": [{ "type": "text", "text": "ok" }],
            "structuredContent": view
        });
        self.monitor_scan = Some(MonitorScan {
            finished: Instant::now(),
            lang,
            scan: cfg.scan,
            tmp: cfg.tmp,
            view,
        });
        response
    }
}

#[cfg(test)]
mod tests;
