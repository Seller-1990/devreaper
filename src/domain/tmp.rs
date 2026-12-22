use crate::domain::env::ProcessHit;
use crate::i18n::tr;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TmpRoot {
    PrivateTmp,
    UserTmpDir,
}

impl TmpRoot {
    pub fn label(self) -> &'static str {
        match self {
            Self::PrivateTmp => {
                if cfg!(target_os = "macos") {
                    "/private/tmp"
                } else if cfg!(target_os = "windows") {
                    "%TEMP%"
                } else {
                    "/tmp"
                }
            }
            Self::UserTmpDir => {
                if cfg!(target_os = "windows") {
                    "%TMP%"
                } else {
                    "$TMPDIR"
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TmpDisposition {
    ProtectedSystem,
    LockedByProcess,
    KeepLatest,
    CoolingDown,
    Reclaimable,
}

impl TmpDisposition {
    pub fn badge(self) -> &'static str {
        match self {
            Self::ProtectedSystem => tr("🛡 保护", "🛡 Prot"),
            Self::LockedByProcess => tr("🔒 占用", "🔒 Busy"),
            Self::KeepLatest => tr("★ 保留", "★ Keep"),
            Self::CoolingDown => tr("⏳ 冷却", "⏳ Cool"),
            Self::Reclaimable => tr("✓ 可收", "✓ Free"),
        }
    }

    pub fn is_reclaimable(self) -> bool {
        matches!(self, Self::Reclaimable)
    }

    pub fn is_deletable_manually(self) -> bool {
        matches!(
            self,
            Self::Reclaimable | Self::KeepLatest | Self::CoolingDown
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TmpEntry {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub dev_id: u64,
    pub root: TmpRoot,
    pub group_key: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub modified_at: Option<DateTime<Utc>>,
    pub disposition: TmpDisposition,
    pub reason: String,
    pub active_pids: Vec<u32>,
    pub active_procs: Vec<ProcessHit>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TmpGroup {
    pub group_key: String,
    pub root: TmpRoot,
    pub dev_id: u64,
    pub total_bytes: u64,
    pub reclaimable_bytes: u64,
    pub item_count: usize,
    pub reclaimable_count: usize,
    pub locked_count: usize,
    pub latest_modified_at: Option<DateTime<Utc>>,
    pub entries: Vec<TmpEntry>,
}

impl TmpGroup {
    /// Entries are already ordered newest first and have their final retention decisions.
    pub(crate) fn from_entries(root: TmpRoot, group_key: String, entries: Vec<TmpEntry>) -> Self {
        let mut group = Self {
            root,
            group_key,
            dev_id: entries.first().map_or(0, |e| e.dev_id),
            item_count: entries.len(),
            latest_modified_at: entries.first().and_then(|e| e.modified_at),
            total_bytes: 0,
            reclaimable_bytes: 0,
            reclaimable_count: 0,
            locked_count: 0,
            entries,
        };
        for entry in &group.entries {
            group.total_bytes += entry.size_bytes;
            if entry.disposition.is_reclaimable() {
                group.reclaimable_bytes += entry.size_bytes;
                group.reclaimable_count += 1;
            }
            if entry.disposition == TmpDisposition::LockedByProcess {
                group.locked_count += 1;
            }
        }
        group
    }
}

/// These totals include files omitted from the displayed groups.
#[derive(Debug, Clone, Copy, Default)]
pub struct TmpVolumeStats {
    pub protected_count: usize,
    pub last_24h_bytes: u64,
}
