use crate::domain::tmp::TmpVolumeStats;
use crate::domain::{DiskUsage, ScanReport, TmpGroup};
use crate::platform::disk::volume_key;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

pub(super) fn volume_keys(disks: &[DiskUsage]) -> BTreeMap<PathBuf, String> {
    disks
        .iter()
        .map(|disk| (disk.mount_point.clone(), volume_key(&disk.mount_point)))
        .collect()
}

/// Only combine complete, mounted snapshots. Keep temp groups from distinct
/// volumes separate even when two roots have the same pattern.
pub(super) fn combined_report(
    disks: &[DiskUsage],
    reports: &HashMap<u64, Arc<ScanReport>>,
) -> Option<Arc<ScanReport>> {
    let mut views = disks.iter().map(|disk| reports.get(&disk.dev_id));
    let mut report = views.next()??.as_ref().clone();
    for view in views {
        let view = view?;
        report.disks.extend_from_slice(&view.disks);
        report.envs.extend_from_slice(&view.envs);
        report.runtimes.extend_from_slice(&view.runtimes);
        report.caches.extend_from_slice(&view.caches);
        report.tmp_groups.extend_from_slice(&view.tmp_groups);
        report.tmp_last_24h_bytes = report
            .tmp_last_24h_bytes
            .saturating_add(view.tmp_last_24h_bytes);
        report.tmp_protected_count += view.tmp_protected_count;
    }
    report.envs.sort_by_key(|e| std::cmp::Reverse(e.size_bytes));
    report
        .caches
        .sort_by_key(|c| std::cmp::Reverse(c.size_bytes));
    report
        .tmp_groups
        .sort_by_key(|g| std::cmp::Reverse(g.total_bytes));
    Some(Arc::new(report))
}

/// Move each entry into exactly one view. Switching disks only changes a reference.
/// A listed disk with no matches must have its own empty report.
pub(super) fn split_report(
    report: ScanReport,
    stats: &HashMap<u64, TmpVolumeStats>,
) -> HashMap<u64, Arc<ScanReport>> {
    let mut views = HashMap::new();
    for disk in &report.disks {
        let tmp = stats.get(&disk.dev_id).copied().unwrap_or_default();
        let single = report.disks.len() == 1 && stats.is_empty();
        views.insert(
            disk.dev_id,
            ScanReport {
                generated_at: report.generated_at,
                duration_ms: report.duration_ms,
                disks: vec![disk.clone()],
                runtimes: Vec::new(),
                envs: Vec::new(),
                caches: Vec::new(),
                tmp_groups: Vec::new(),
                tmp_protected_count: if single {
                    report.tmp_protected_count
                } else {
                    tmp.protected_count
                },
                tmp_last_24h_bytes: if single {
                    report.tmp_last_24h_bytes
                } else {
                    tmp.last_24h_bytes
                },
            },
        );
    }
    for env in report.envs {
        if let Some(view) = views.get_mut(&env.dev_id) {
            view.envs.push(env);
        }
    }
    for runtime in report.runtimes {
        if let Some(view) = views.get_mut(&runtime.dev_id) {
            view.runtimes.push(runtime);
        }
    }
    for cache in report.caches {
        if let Some(view) = views.get_mut(&cache.dev_id) {
            view.caches.push(cache);
        }
    }
    // A temp group is keyed by root kind and name, which can span multiple devices.
    // Keep the scanner's retention decisions, but recount each visible subset.
    for group in report.tmp_groups {
        let mut parts = HashMap::<_, Vec<_>>::new();
        for entry in group.entries {
            parts.entry(entry.dev_id).or_default().push(entry);
        }
        for (dev, entries) in parts {
            if let Some(view) = views.get_mut(&dev) {
                view.tmp_groups.push(TmpGroup::from_entries(
                    group.root,
                    group.group_key.clone(),
                    entries,
                ));
            }
        }
    }
    views
        .into_iter()
        .map(|(id, mut view)| {
            view.tmp_groups
                .sort_by_key(|g| std::cmp::Reverse(g.total_bytes));
            (id, Arc::new(view))
        })
        .collect()
}
