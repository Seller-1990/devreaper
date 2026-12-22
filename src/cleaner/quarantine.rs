use crate::cleaner::audit::append_audit;
use crate::cleaner::safety::{EXTERNAL_VAULT, in_quarantine};
use crate::config::Config;
use crate::domain::{AuditAction, AuditRecord, CleanItem, CleanMode, QuarantineItem};
use crate::i18n::{is_zh, tr};
use crate::platform::disk::{list_disks, path_dev_id, volume_matches, volume_uuid};
use crate::platform::trash::remove_permanent;
use chrono::{DateTime, Duration, Utc};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(serde::Serialize, serde::Deserialize)]
struct StoredItem {
    #[serde(flatten)]
    item: QuarantineItem,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    volume_uuid: Option<String>,
}

/// 延迟隔离仓管理器：同盘毫秒级 rename 暂存 -> 缓冲期内一键原路还原 -> 到期或低盘急救自动物理释放
#[derive(Debug, Clone)]
pub struct QuarantineStore {
    root_dir: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub struct PurgeSummary {
    pub purged_count: usize,
    pub freed_bytes: u64,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RestoreSummary {
    pub restored_count: usize,
    pub restored_bytes: u64,
    pub errors: Vec<String>,
}

impl QuarantineStore {
    pub fn default_store() -> Self {
        Self::new(Config::quarantine_dir())
    }

    pub fn new(root_dir: PathBuf) -> Self {
        Self { root_dir }
    }

    fn records_dir(&self) -> PathBuf {
        self.root_dir.join("records")
    }

    fn default_payloads_dir(&self) -> PathBuf {
        self.root_dir.join("payloads")
    }

    fn record_path(&self, id: &str) -> PathBuf {
        self.records_dir().join(format!("{id}.json"))
    }

    /// 将清理目标毫秒级移入延迟隔离仓（不拷贝数据）
    pub fn quarantine_item(
        &self,
        item: &CleanItem,
        retention_hours: u64,
        now: DateTime<Utc>,
    ) -> Result<QuarantineItem, String> {
        let source = fs::canonicalize(&item.path).map_err(|e| e.to_string())?;
        if in_quarantine(&source) || source.starts_with(&self.root_dir) {
            return Err(tr("文件已在隔离仓中", "Item is already in quarantine").into());
        }
        let records_dir = self.records_dir();
        let payloads_dir = self.default_payloads_dir();
        fs::create_dir_all(&records_dir).map_err(|e| format!("创建隔离仓元数据目录失败: {e}"))?;
        fs::create_dir_all(&payloads_dir).map_err(|e| format!("创建隔离仓存储目录失败: {e}"))?;

        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let id = format!(
            "{}-{}-{}-{seq}",
            now.format("%Y%m%d%H%M%S"),
            item.id
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .take(8)
                .collect::<String>(),
            std::process::id(),
        );

        let src_dev = path_dev_id(&item.path);
        let vault_dev = path_dev_id(&payloads_dir);

        // 同盘直接移入主隔离仓；跨盘（如外接 SSD）则在对应卷下建 `.devreaper-quarantine` 实现零拷贝秒移
        let payload_path = if src_dev != 0 && src_dev == vault_dev {
            payloads_dir.join(&id)
        } else if let Some(ext_vault) = find_same_disk_vault(src_dev) {
            fs::create_dir_all(&ext_vault)
                .map_err(|e| format!("在外接卷创建隔离仓失败 ({}): {e}", ext_vault.display()))?;
            ext_vault.join(&id)
        } else {
            payloads_dir.join(&id)
        };

        let parent = payload_path.parent().unwrap();
        if src_dev == 0 || path_dev_id(parent) != src_dev || parent.is_symlink() {
            return Err(tr("无法确认同盘隔离仓", "Cannot verify a same-volume vault").into());
        }
        let record = StoredItem {
            volume_uuid: volume_uuid(parent),
            item: QuarantineItem {
                id: id.clone(),
                kind: item.kind,
                name: item.name.clone(),
                original_path: item.path.clone(),
                payload_path: payload_path.clone(),
                dev_id: src_dev,
                size_bytes: item.size_bytes,
                reason: item.reason.clone(),
                quarantined_at: now,
                expires_at: now
                    .checked_add_signed(
                        Duration::try_hours(
                            i64::try_from(retention_hours.max(1))
                                .map_err(|_| "Invalid retention period")?,
                        )
                        .ok_or("Invalid retention period")?,
                    )
                    .ok_or("Invalid retention period")?,
            },
        };

        // Reserve a unique record before moving anything. A full disk, serialization
        // failure or ID collision must leave the original in place.
        let json = serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?;
        let record_path = self.record_path(&id);
        if payload_path.try_exists().map_err(|e| e.to_string())? {
            return Err(tr("隔离目标已存在", "Quarantine destination already exists").into());
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&record_path)
            .map_err(|e| {
                format!(
                    "{} {e}",
                    tr("无法创建隔离记录", "Cannot create quarantine record")
                )
            })?;
        if let Err(e) = file.write_all(&json).and_then(|_| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(&record_path);
            return Err(format!(
                "{} {e}",
                tr("无法保存隔离记录", "Cannot save quarantine record")
            ));
        }
        drop(file);
        if let Err(e) = fs::rename(&item.path, &payload_path) {
            let _ = fs::remove_file(&record_path);
            return Err(if is_zh() {
                format!("移入延迟隔离仓失败（可能跨卷或无权限，可改用系统废纸篓）: {e}")
            } else {
                format!("Failed to move into quarantine (try Trash mode for cross-volume): {e}")
            });
        }

        Ok(record.item)
    }

    /// 列出隔离仓内所有有效项目（按隔离时间倒序，最新在前）
    pub fn list_items(&self) -> Vec<QuarantineItem> {
        let Ok(rd) = fs::read_dir(self.records_dir()) else {
            return Vec::new();
        };
        let mut items = Vec::new();
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            // Never delete metadata during a read. A removable volume can be
            // offline, a permission temporarily unavailable, or a move in progress.
            if let Some(id) = p.file_stem().and_then(|s| s.to_str())
                && let Ok(item) = self.read_record(id)
            {
                items.push(item);
            }
        }
        items.sort_by_key(|item| std::cmp::Reverse(item.quarantined_at));
        items
    }

    fn read_record(&self, id: &str) -> Result<QuarantineItem, String> {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err(tr("无效的隔离记录 ID", "Invalid quarantine ID").into());
        }
        let raw = fs::read(self.record_path(id)).map_err(|e| e.to_string())?;
        let stored: StoredItem = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
        let mut item = stored.item;
        let parent = item.payload_path.parent();
        if item.id != id
            || item.payload_path.file_name() != Some(id.as_ref())
            || (parent != Some(self.default_payloads_dir().as_path())
                && parent.and_then(Path::file_name) != Some(EXTERNAL_VAULT.as_ref()))
        {
            return Err(tr(
                "隔离记录与文件不匹配",
                "Quarantine record does not match its payload",
            )
            .into());
        }
        // Old records may only have the pre-unmount device number. Never
        // attribute or purge a file based on that number.
        item.dev_id = path_dev_id(&item.payload_path);
        if item.dev_id == 0
            || !item.payload_path.exists()
            || item.payload_path.is_symlink()
            || parent.is_none_or(|dir| {
                dir.is_symlink()
                    || path_dev_id(dir) != item.dev_id
                    || stored
                        .volume_uuid
                        .is_some_and(|uuid| volume_uuid(dir) != Some(uuid))
            })
        {
            return Err(tr(
                "隔离文件不可用，请检查原磁盘",
                "Check the original quarantine volume",
            )
            .into());
        }
        Ok(item)
    }

    pub fn resolve_item(&self, prefix: &str) -> Result<QuarantineItem, String> {
        let prefix = prefix.trim();
        if prefix.is_empty() {
            return Err(tr("请提供隔离记录 ID", "Provide a quarantine ID").into());
        }
        let items = self.list_items();
        if let Some(exact) = items.iter().find(|item| item.id == prefix) {
            return Ok(exact.clone());
        }
        let mut matches = items.into_iter().filter(|item| item.id.starts_with(prefix));
        let first = matches.next().ok_or_else(|| {
            tr(
                "找不到隔离项，请检查磁盘是否已连接",
                "Item unavailable. Check that the drive is connected.",
            )
            .to_string()
        })?;
        if matches.next().is_some() {
            return Err(tr(
                "匹配到多条隔离记录，请提供完整 ID",
                "Ambiguous quarantine ID. Use the full ID.",
            )
            .into());
        }
        Ok(first)
    }

    pub fn total_bytes(&self) -> u64 {
        self.list_items().iter().map(|i| i.size_bytes).sum()
    }

    /// 一键原路还原隔离仓中的项目（绝不覆盖原路径下已存在的新文件）
    pub fn restore_item(&self, id: &str, write_audit: bool) -> Result<QuarantineItem, String> {
        self.restore_item_on_volume(id, write_audit, None)
    }

    pub(crate) fn restore_item_on_volume(
        &self,
        id: &str,
        write_audit: bool,
        volume: Option<&str>,
    ) -> Result<QuarantineItem, String> {
        let rec_path = self.record_path(id);
        let item = self.read_record(id)?;
        if volume.is_some_and(|key| !volume_matches(&item.payload_path, key)) {
            return Err(tr("磁盘已变化，请重新确认", "Volume changed. Review again.").into());
        }
        if !item.payload_path.exists() {
            return Err(tr(
                "暂时无法读取隔离文件，请检查磁盘连接后重试",
                "Quarantined file unavailable. Check the drive and retry.",
            )
            .into());
        }

        if fs::symlink_metadata(&item.original_path).is_ok() {
            return Err(if is_zh() {
                format!(
                    "原路径已存在新文件/目录，拒绝覆盖: {}",
                    item.original_path.display()
                )
            } else {
                format!(
                    "Original path already exists; refusing to overwrite: {}",
                    item.original_path.display()
                )
            });
        }

        if let Some(parent) = item.original_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("重建原父目录失败: {e}"))?;
        }

        restore_move(&item.payload_path, &item.original_path).map_err(|e| {
            if is_zh() {
                format!("原路还原失败: {e}")
            } else {
                format!("Failed to restore item: {e}")
            }
        })?;

        let _ = fs::remove_file(&rec_path);

        if write_audit {
            let _ = append_audit(&AuditRecord {
                timestamp: Utc::now(),
                action: AuditAction::QuarantineRestore,
                mode: Some(CleanMode::Quarantine),
                target_path: Some(item.original_path.clone()),
                target_name: item.name.clone(),
                bytes: item.size_bytes,
                backup_path: None,
                status: "restored".to_string(),
                message: tr("从延迟隔离仓一键原路还原", "Restored from quarantine").to_string(),
            });
        }

        Ok(item)
    }

    /// 批量原路还原隔离仓内的全部项目（若某项原路径已存在新文件则安全跳过，不影响其余项目）
    pub fn restore_all(&self, write_audit: bool) -> RestoreSummary {
        self.restore_list(self.list_items(), write_audit, |_| None)
    }

    pub(crate) fn restore_confirmed_on_volume(
        &self,
        ids: &[String],
        write_audit: bool,
        volume: &str,
    ) -> RestoreSummary {
        match self.confirmed_items(ids, Some(volume)) {
            Ok(items) => self.restore_list(items, write_audit, |_| Some(volume)),
            Err(e) => RestoreSummary {
                errors: vec![e],
                ..Default::default()
            },
        }
    }

    /// The web view can select a subset across several volumes. Never expand
    /// an ID prefix or include entries added after the dialog was opened.
    pub(crate) fn restore_selected(
        &self,
        selected: &std::collections::HashMap<&str, &str>,
        write_audit: bool,
    ) -> Result<RestoreSummary, String> {
        let mut items = self.list_items();
        items.retain(|item| selected.contains_key(item.id.as_str()));
        if items.is_empty() || items.len() != selected.len() {
            return Err(tr(
                "所选隔离项已变化，请刷新后重新选择。",
                "The selected items changed. Refresh and select them again.",
            )
            .into());
        }
        if items
            .iter()
            .any(|item| !volume_matches(&item.payload_path, selected[item.id.as_str()]))
        {
            return Err(tr("磁盘已变化，请重新确认", "Volume changed. Review again.").into());
        }
        Ok(self.restore_list(items, write_audit, |id| Some(selected[id])))
    }

    fn restore_list<'a>(
        &self,
        items: Vec<QuarantineItem>,
        write_audit: bool,
        volume: impl Fn(&str) -> Option<&'a str>,
    ) -> RestoreSummary {
        let mut summary = RestoreSummary::default();
        for item in items {
            match self.restore_item_on_volume(&item.id, write_audit, volume(&item.id)) {
                Ok(restored) => {
                    summary.restored_count += 1;
                    summary.restored_bytes =
                        summary.restored_bytes.saturating_add(restored.size_bytes);
                }
                Err(e) => summary.errors.push(format!("{}: {e}", item.name)),
            }
        }
        summary
    }

    /// 物理释放单个隔离项
    pub fn purge_one(&self, id: &str, reason: &str, write_audit: bool) -> Result<u64, String> {
        self.purge_on_device(id, reason, write_audit, None)
    }

    pub(crate) fn purge_on_device(
        &self,
        id: &str,
        reason: &str,
        write_audit: bool,
        device: Option<u64>,
    ) -> Result<u64, String> {
        let rec_path = self.record_path(id);
        let item = self.read_record(id)?;
        if device.is_some_and(|dev| item.dev_id != dev) {
            return Err(tr("磁盘已变化，请重新确认", "Volume changed. Review again.").into());
        }
        // Missing or inaccessible payloads must not be reported as freed.
        remove_permanent(&item.payload_path)?;
        let _ = fs::remove_file(&rec_path);

        if write_audit {
            let _ = append_audit(&AuditRecord {
                timestamp: Utc::now(),
                action: AuditAction::QuarantinePurge,
                mode: Some(CleanMode::Permanent),
                target_path: Some(item.original_path.clone()),
                target_name: item.name.clone(),
                bytes: item.size_bytes,
                backup_path: None,
                status: "purged".to_string(),
                message: reason.to_string(),
            });
        }

        Ok(item.size_bytes)
    }

    /// 自动物理释放所有已过期的隔离项
    pub fn purge_expired(&self, now: DateTime<Utc>, write_audit: bool) -> PurgeSummary {
        self.purge_due(now, write_audit, |_| true)
    }

    pub(crate) fn purge_expired_on_volume(&self, now: DateTime<Utc>, volume: &str) -> PurgeSummary {
        self.purge_due(now, true, |item| volume_matches(&item.payload_path, volume))
    }

    /// Newly expired entries were not part of the multi-volume confirmation.
    pub(crate) fn purge_confirmed_expired_on_volume(
        &self,
        now: DateTime<Utc>,
        ids: &[String],
        volume: &str,
    ) -> PurgeSummary {
        let expected: std::collections::HashSet<_> = ids.iter().collect();
        self.purge_due(now, true, |item| {
            expected.contains(&item.id) && volume_matches(&item.payload_path, volume)
        })
    }

    /// The console and foreground tasks only have authority over their own verified runs.
    pub(crate) fn purge_expired_tasks(&self) -> PurgeSummary {
        self.purge_due(Utc::now(), true, |item| item.reason.starts_with("task:"))
    }

    fn purge_due(
        &self,
        now: DateTime<Utc>,
        write_audit: bool,
        in_scope: impl Fn(&QuarantineItem) -> bool,
    ) -> PurgeSummary {
        let mut summary = PurgeSummary::default();
        let reason = tr(
            "延迟隔离仓到期自动物理释放",
            "Auto-purged after quarantine expiry",
        );
        let due: Vec<_> = self
            .list_items()
            .into_iter()
            .filter(|i| i.is_expired(now) && in_scope(i))
            .collect();
        let targets: Vec<_> = due
            .iter()
            .filter(|i| i.reason.starts_with("task:"))
            .map(|i| i.payload_path.clone())
            .collect();
        let busy = (!targets.is_empty()).then(|| {
            let procs = crate::platform::process::ProcessSnapshot::capture();
            let open = crate::platform::open_files::OpenFileSnapshot::capture_current_user()
                .pids_holding_targets(&targets);
            (procs, open, Config::load())
        });
        for item in due {
            if item.reason.starts_with("task:")
                && (busy.as_ref().is_none_or(|(procs, open, cfg)| {
                    !procs.matches_dir(&item.payload_path).is_empty()
                        || open.contains_key(&item.payload_path)
                        || cfg.is_protected_env(&item.original_path)
                        || cfg.is_protected_env(&item.payload_path)
                }) || !crate::task::finish::expired_and_verified(&item))
            {
                continue;
            }
            match self.purge_on_device(&item.id, reason, write_audit, Some(item.dev_id)) {
                Ok(bytes) => {
                    summary.purged_count += 1;
                    summary.freed_bytes = summary.freed_bytes.saturating_add(bytes);
                }
                Err(e) => summary.errors.push(format!("{}: {e}", item.name)),
            }
        }
        summary
    }

    /// 急救穿透释放：当磁盘跌破急救红线时，按最旧优先清空指定卷（或全部）的隔离仓，直到凑够所需空间
    pub fn purge_emergency(
        &self,
        dev_id_filter: Option<u64>,
        need_bytes: u64,
        write_audit: bool,
    ) -> PurgeSummary {
        let mut summary = PurgeSummary::default();
        let mut items: Vec<QuarantineItem> = self
            .list_items()
            .into_iter()
            .filter(|i| dev_id_filter.is_none_or(|d| i.dev_id == d))
            .filter(|i| !i.reason.starts_with("task:"))
            .collect();
        // 最旧优先释放
        items.sort_by_key(|a| a.quarantined_at);

        let reason = tr(
            "磁盘跌破急救红线，优先穿透释放隔离仓空间",
            "Emergency disk pressure: purged oldest quarantined item",
        );

        for item in items {
            if summary.freed_bytes >= need_bytes {
                break;
            }
            match self.purge_on_device(&item.id, reason, write_audit, dev_id_filter) {
                Ok(bytes) => {
                    summary.purged_count += 1;
                    summary.freed_bytes = summary.freed_bytes.saturating_add(bytes);
                }
                Err(e) => summary.errors.push(format!("{}: {e}", item.name)),
            }
        }
        summary
    }

    /// 清空全部隔离仓
    pub fn purge_all(&self, write_audit: bool) -> PurgeSummary {
        self.purge_list(self.list_items(), write_audit)
    }

    pub fn purge_confirmed(&self, ids: &[String], write_audit: bool) -> PurgeSummary {
        self.purge_confirmed_on_volume(ids, write_audit, None)
    }

    pub(crate) fn purge_confirmed_on_volume(
        &self,
        ids: &[String],
        write_audit: bool,
        volume: Option<&str>,
    ) -> PurgeSummary {
        match self.confirmed_items(ids, volume) {
            Ok(items) => self.purge_list(items, write_audit),
            Err(e) => PurgeSummary {
                errors: vec![e],
                ..Default::default()
            },
        }
    }

    fn confirmed_items(
        &self,
        ids: &[String],
        volume: Option<&str>,
    ) -> Result<Vec<QuarantineItem>, String> {
        let mut items = self.list_items();
        if let Some(key) = volume {
            items.retain(|i| volume_matches(&i.payload_path, key));
        }
        let expected: std::collections::HashSet<_> = ids.iter().collect();
        if ids.len() != items.len() || items.iter().any(|i| !expected.contains(&i.id)) {
            return Err(tr(
                "隔离仓内容已变化，未操作任何文件。请刷新后重新确认。",
                "Quarantine changed. No files changed. Refresh and review again.",
            )
            .into());
        }
        Ok(items)
    }

    fn purge_list(&self, items: Vec<QuarantineItem>, write_audit: bool) -> PurgeSummary {
        let mut summary = PurgeSummary::default();
        let reason = tr("手动清空延迟隔离仓", "Manual quarantine purge");
        for item in items {
            match self.purge_on_device(&item.id, reason, write_audit, Some(item.dev_id)) {
                Ok(bytes) => {
                    summary.purged_count += 1;
                    summary.freed_bytes = summary.freed_bytes.saturating_add(bytes);
                }
                Err(e) => summary.errors.push(format!("{}: {e}", item.name)),
            }
        }
        summary
    }
}

// A build can recreate the destination between the occupancy check and rename.
// Refuse replacement in the move itself where the OS provides that option.
fn restore_move(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    fs::rename(from, to)
}

fn find_same_disk_vault(target_dev: u64) -> Option<PathBuf> {
    if target_dev == 0 {
        return None;
    }
    for disk in list_disks() {
        if disk.dev_id == target_dev && disk.mount_point != Path::new("/") {
            return Some(disk.mount_point.join(EXTERNAL_VAULT));
        }
    }
    None
}

#[cfg(test)]
mod volume_tests {
    use super::*;
    use crate::domain::CleanTargetKind;
    use crate::platform::disk::volume_key;

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn restore_move_itself_refuses_to_replace_a_new_destination() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("payload");
        let to = dir.path().join("rebuilt");
        fs::write(&from, "old").unwrap();
        fs::write(&to, "new").unwrap();
        assert!(restore_move(&from, &to).is_err());
        assert_eq!(fs::read(&from).unwrap(), b"old");
        assert_eq!(fs::read(&to).unwrap(), b"new");
    }

    #[test]
    fn reviewed_subset_validates_every_id_and_volume_then_skips_new_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        let store = QuarantineStore::new(dir.path().join("vault"));
        let add = |name: &str| {
            let item = CleanItem {
                id: name.into(),
                kind: CleanTargetKind::Tmp,
                name: name.into(),
                path: dir.path().join(name),
                size_bytes: 4,
                reason: "test".into(),
                needs_dep_backup: false,
            };
            fs::write(&item.path, "test").unwrap();
            store.quarantine_item(&item, 1, Utc::now()).unwrap()
        };
        let a = add("first");
        let b = add("second");
        let key = volume_key(dir.path());
        let mut selected = std::collections::HashMap::from([
            (a.id.as_str(), key.as_str()),
            (b.id.as_str(), "wrong-volume"),
        ]);
        assert!(store.restore_selected(&selected, false).is_err());
        selected.remove(b.id.as_str());
        selected.insert(&b.id[..10], &key);
        assert!(store.restore_selected(&selected, false).is_err());
        assert!(a.payload_path.exists() && b.payload_path.exists());

        selected.remove(&b.id[..10]);
        selected.insert(&b.id, &key);
        let later = add("later");
        fs::write(&b.original_path, "new").unwrap();
        let result = store.restore_selected(&selected, false).unwrap();
        assert_eq!((result.restored_count, result.restored_bytes), (1, 4));
        assert_eq!(result.errors.len(), 1);
        assert_eq!(fs::read(&a.original_path).unwrap(), b"test");
        assert_eq!(fs::read(&b.original_path).unwrap(), b"new");
        assert_eq!(fs::read(&b.payload_path).unwrap(), b"test");
        assert!(later.payload_path.exists() && !later.original_path.exists());
        assert_eq!(store.list_items().len(), 2);
    }

    #[test]
    fn quarantine_requires_the_selected_disk_and_the_confirmed_inventory() {
        let dir = tempfile::tempdir().unwrap();
        let store = QuarantineStore::new(dir.path().join("vault"));
        let item = CleanItem {
            id: "scope".into(),
            kind: CleanTargetKind::Tmp,
            name: "tmp".into(),
            path: dir.path().join("tmp"),
            size_bytes: 4,
            reason: "test".into(),
            needs_dep_backup: false,
        };
        fs::write(&item.path, "test").unwrap();
        let now = Utc::now();
        let q = store
            .quarantine_item(&item, 1, now - Duration::hours(2))
            .unwrap();
        let ids = [q.id.clone()];
        let key = volume_key(dir.path());
        let other = format!("{key}-other");
        assert_eq!(store.purge_expired_on_volume(now, &other).purged_count, 0);
        assert_eq!(
            store
                .purge_confirmed_expired_on_volume(now, &[], &key)
                .purged_count,
            0
        );
        assert_eq!(
            store
                .purge_confirmed_expired_on_volume(now, &ids, &other)
                .purged_count,
            0
        );
        assert_eq!(
            store
                .purge_confirmed_on_volume(&ids, false, Some(&other))
                .purged_count,
            0
        );
        assert!(
            store
                .restore_item_on_volume(&q.id, false, Some(&other))
                .is_err()
        );
        assert_eq!(
            store
                .restore_confirmed_on_volume(&ids, false, &other)
                .restored_count,
            0
        );
        assert!(
            !store
                .restore_confirmed_on_volume(&[], false, &key)
                .errors
                .is_empty()
        );
        assert!(q.payload_path.exists() && !item.path.exists());
        assert_eq!(
            store
                .restore_confirmed_on_volume(&ids, false, &key)
                .restored_count,
            1
        );
        assert_eq!(fs::read(&item.path).unwrap(), b"test");
    }
}
