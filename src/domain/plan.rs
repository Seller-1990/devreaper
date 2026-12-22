use crate::i18n::tr;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanMode {
    Quarantine,
    Trash,
    Permanent,
}

impl CleanMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Quarantine => tr("延迟隔离仓（可一键还原）", "Quarantine (Reversible)"),
            Self::Trash => tr("移入系统废纸篓", "Move to Trash"),
            Self::Permanent => tr("立即彻底释放", "Delete Permanently"),
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Quarantine => Self::Trash,
            Self::Trash => Self::Permanent,
            Self::Permanent => Self::Quarantine,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanTargetKind {
    Env,
    Tmp,
    Cache,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanItem {
    pub id: String,
    pub kind: CleanTargetKind,
    pub name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub reason: String,
    pub needs_dep_backup: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkipEntry {
    pub path: PathBuf,
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanPlan {
    pub mode: CleanMode,
    pub backup_deps: bool,
    pub items: Vec<CleanItem>,
    pub skipped: Vec<SkipEntry>,
}

impl CleanPlan {
    pub fn total_reclaim_bytes(&self) -> u64 {
        self.items.iter().map(|i| i.size_bytes).sum()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanOutcome {
    pub succeeded: usize,
    /// Used by the console to deselect only confirmed successes in a batch.
    #[serde(skip)]
    pub succeeded_paths: Vec<PathBuf>,
    #[serde(skip)]
    pub quarantine_ids: Vec<String>,
    pub failed: usize,
    pub skipped_runtime: usize,
    pub freed_bytes: u64,
    pub quarantined_bytes: u64,
    pub backups_created: Vec<PathBuf>,
    pub errors: Vec<String>,
    pub skipped_details: Vec<SkipEntry>,
}

/// 延迟隔离仓内的单条可还原记录
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuarantineItem {
    pub id: String,
    pub kind: CleanTargetKind,
    pub name: String,
    pub original_path: PathBuf,
    pub payload_path: PathBuf,
    pub dev_id: u64,
    pub size_bytes: u64,
    pub reason: String,
    pub quarantined_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

impl QuarantineItem {
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        now >= self.expires_at
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditAction {
    ManualClean,
    TaskQuarantine,
    GuardAutoReap,
    QuarantineRestore,
    QuarantinePurge,
    LowDiskAlert,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditRecord {
    pub timestamp: DateTime<Utc>,
    pub action: AuditAction,
    pub mode: Option<CleanMode>,
    pub target_path: Option<PathBuf>,
    pub target_name: String,
    pub bytes: u64,
    pub backup_path: Option<PathBuf>,
    pub status: String,
    pub message: String,
}
