use crate::domain::env::{CacheEntry, EnvEntry, EnvStatus, SystemRuntime};
use crate::domain::tmp::TmpGroup;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskUsage {
    pub name: String,
    pub mount_point: PathBuf,
    pub dev_id: u64,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanReport {
    pub generated_at: DateTime<Utc>,
    pub duration_ms: u64,
    pub disks: Vec<DiskUsage>,
    pub runtimes: Vec<SystemRuntime>,
    pub envs: Vec<EnvEntry>,
    pub caches: Vec<CacheEntry>,
    pub tmp_groups: Vec<TmpGroup>,
    pub tmp_protected_count: usize,
    pub tmp_last_24h_bytes: u64,
}

impl ScanReport {
    pub fn primary_disk(&self) -> Option<&DiskUsage> {
        self.disks
            .iter()
            .find(|d| d.is_primary)
            .or_else(|| self.disks.first())
    }

    pub fn total_runtime_bytes(&self) -> u64 {
        self.runtimes.iter().map(|r| r.size_bytes).sum()
    }

    pub fn total_env_bytes(&self) -> u64 {
        self.env_bytes(None)
    }

    pub fn env_bytes_on_dev(&self, dev_id: u64) -> u64 {
        self.env_bytes(Some(dev_id))
    }

    fn env_bytes(&self, device: Option<u64>) -> u64 {
        let nodes: std::collections::HashSet<_> = self
            .envs
            .iter()
            .filter(|e| e.kind == super::EnvKind::NodeModules)
            .map(|e| e.path.as_path())
            .collect();
        self.envs
            .iter()
            .filter(|e| device.is_none_or(|id| id == e.dev_id))
            .filter(|e| {
                e.kind != super::EnvKind::ViteBuild
                    || !e.path.parent().is_some_and(|p| nodes.contains(p))
            })
            .map(|e| e.size_bytes)
            .sum()
    }

    pub fn reclaimable_env_bytes(&self) -> u64 {
        self.envs
            .iter()
            .filter(|e| e.status.is_cleanable_by_default())
            .map(|e| e.size_bytes)
            .sum()
    }

    pub fn running_env_count(&self) -> usize {
        self.envs
            .iter()
            .filter(|e| e.status == EnvStatus::Running)
            .count()
    }

    pub fn orphan_env_count(&self) -> usize {
        self.envs
            .iter()
            .filter(|e| e.status == EnvStatus::OrphanOrBroken)
            .count()
    }

    pub fn rebuildable_env_count(&self) -> usize {
        self.envs
            .iter()
            .filter(|e| e.status == EnvStatus::Rebuildable)
            .count()
    }

    pub fn stale_env_count(&self) -> usize {
        self.envs
            .iter()
            .filter(|e| e.status == EnvStatus::Stale)
            .count()
    }

    pub fn cleanable_caches(&self) -> impl Iterator<Item = &CacheEntry> {
        self.caches.iter().filter(|c| c.is_cleanable())
    }

    pub fn visible_caches(&self) -> impl Iterator<Item = &CacheEntry> {
        self.caches.iter().filter(|c| c.in_inventory())
    }

    pub fn occupied_cache_bytes(&self) -> u64 {
        self.visible_caches().map(|c| c.size_bytes).sum()
    }

    /// Legacy cache_total_bytes is the estimate used by existing clients.
    pub fn total_cache_bytes(&self) -> u64 {
        self.cleanable_cache_bytes()
    }

    pub fn cleanable_cache_bytes(&self) -> u64 {
        self.cleanable_caches().map(CacheEntry::disk_bytes).sum()
    }

    pub fn cache_bytes_on_dev(&self, dev_id: u64) -> u64 {
        self.visible_caches()
            .filter(|c| c.dev_id == dev_id)
            .map(|c| c.size_bytes)
            .sum()
    }

    pub fn total_tmp_bytes(&self) -> u64 {
        self.tmp_groups.iter().map(|g| g.total_bytes).sum()
    }

    pub fn tmp_bytes_on_dev(&self, dev_id: u64) -> u64 {
        self.tmp_groups
            .iter()
            .filter(|g| g.dev_id == dev_id)
            .map(|g| g.total_bytes)
            .sum()
    }

    pub fn reclaimable_tmp_bytes(&self) -> u64 {
        self.tmp_groups.iter().map(|g| g.reclaimable_bytes).sum()
    }

    pub fn total_reclaimable_bytes(&self) -> u64 {
        self.reclaimable_env_bytes() + self.reclaimable_tmp_bytes()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardStatus {
    pub installed: bool,
    pub running: bool,
    pub pid: Option<u32>,
    pub rss_bytes: Option<u64>,
    pub plist_path: PathBuf,
    pub binary_path: Option<PathBuf>,
}
