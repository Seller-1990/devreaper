pub mod env;
pub mod plan;
pub mod report;
pub mod tmp;

pub use env::{
    CacheCategory, CacheEntry, EnvEntry, EnvKind, EnvStatus, ProcessHit, ReconstructInfo, RuntimeCategory,
    SystemRuntime,
};
pub use plan::{
    AuditAction, AuditRecord, CleanItem, CleanMode, CleanOutcome, CleanPlan, CleanTargetKind,
    QuarantineItem, SkipEntry,
};
pub use report::{DiskUsage, GuardStatus, ScanReport};
pub use tmp::{TmpDisposition, TmpEntry, TmpGroup, TmpRoot};

use crate::i18n::{is_zh, tr};
use chrono::{DateTime, Utc};
use std::path::Path;

/// 稳定的 FNV-1a 64-bit 短哈希 ID（无需外部哈希依赖）
pub fn stable_path_id(path: &Path) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in path.to_string_lossy().as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:012x}")
}

/// 统一的人类可读体积格式（十进制对齐 macOS Finder / 也保留清晰单位）
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    const TIB: f64 = GIB * 1024.0;

    let b = bytes as f64;
    if b >= TIB {
        format!("{:.2} TiB", b / TIB)
    } else if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.0} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// A nonempty inventory with no estimated bytes contains prune-only caches.
pub fn format_cache_estimate(occupied: u64, estimated: u64) -> String {
    if occupied > 0 && estimated == 0 {
        tr("清理后确定", "After cleanup").into()
    } else {
        format_bytes(estimated)
    }
}

pub fn format_age(dt: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    let Some(t) = dt else {
        return tr("未知", "unknown").to_string();
    };
    let secs = (now - t).num_seconds().max(0);
    if is_zh() {
        if secs < 60 {
            format!("{secs} 秒前")
        } else if secs < 3600 {
            format!("{} 分钟前", secs / 60)
        } else if secs < 86_400 {
            format!("{} 小时前", secs / 3600)
        } else {
            format!("{} 天前", secs / 86_400)
        }
    } else if secs < 60 {
        format!("{secs}s ago")
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86_400 {
        format!("{}h ago", secs / 3600)
    } else {
        format!("{}d ago", secs / 86_400)
    }
}
