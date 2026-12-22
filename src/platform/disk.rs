use crate::domain::DiskUsage;
use serde::Serialize;
use std::collections::HashSet;
#[cfg(unix)]
use std::ffi::CString;
#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use sysinfo::Disks;

#[cfg(target_os = "macos")]
pub(crate) mod apfs;

/// Capacity is a display metric. It carries no device identity or writable path.
#[derive(Default, Debug, Serialize)]
pub(crate) struct StorageSummary {
    pub total_bytes: u64,
    pub available_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drive_count: Option<usize>,
}

impl StorageSummary {
    fn add(&mut self, total: u64, free: u64) {
        self.total_bytes = self.total_bytes.saturating_add(total);
        self.available_bytes = self.available_bytes.saturating_add(free.min(total));
    }
}

pub(crate) fn combined_space(disks: &[DiskUsage]) -> StorageSummary {
    #[cfg(target_os = "macos")]
    {
        apfs::summarize(disks, &apfs::capacities(disks))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut summary = StorageSummary::default();
        for disk in disks {
            summary.add(disk.total_bytes, disk.available_bytes);
        }
        summary
    }
}

const MIN_REAL_DISK_BYTES: u64 = 512 * 1024 * 1024; // 过滤 < 512 MiB 的 .dmg 安装镜像与微型系统卷

// Device numbers can be recycled as soon as a volume is unmounted. Include
// the filesystem UUID when macOS provides one, without spawning diskutil.
#[cfg(target_os = "macos")]
pub(crate) fn volume_uuid(path: &Path) -> Option<String> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut attrs = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        volattr: libc::ATTR_VOL_INFO | libc::ATTR_VOL_UUID,
        ..unsafe { std::mem::zeroed() }
    };
    // getattrlist writes a byte count followed by the single 16-byte UUID.
    let mut buf = [0u8; 20];
    let rc = unsafe {
        libc::getattrlist(
            path.as_ptr(),
            std::ptr::from_mut(&mut attrs).cast(),
            buf.as_mut_ptr().cast(),
            buf.len(),
            0,
        )
    };
    if rc != 0 || u32::from_ne_bytes(buf[..4].try_into().ok()?) != 20 {
        return None;
    }
    let uuid = u128::from_be_bytes(buf[4..].try_into().ok()?);
    (uuid != 0).then(|| format!("{uuid:032x}"))
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn volume_uuid(_: &Path) -> Option<String> {
    None
}

pub(crate) fn volume_key(path: &Path) -> String {
    let dev = path_dev_id(path);
    // On macOS the signed system snapshot and its writable Data volume
    // share st_dev but return different UUIDs. /Users and /private live on Data.
    #[cfg(target_os = "macos")]
    let path = {
        let data = Path::new("/System/Volumes/Data");
        if path == Path::new("/") && dev != 0 && path_dev_id(data) == dev {
            data
        } else {
            path
        }
    };
    format!("{}:{}", dev, volume_uuid(path).unwrap_or_default())
}

pub(crate) fn volume_matches(path: &Path, key: &str) -> bool {
    path.exists() && !key.starts_with("0:") && volume_key(path) == key
}

#[cfg(unix)]
pub fn path_dev_id(path: &Path) -> u64 {
    fs::symlink_metadata(path).map(|m| m.dev()).unwrap_or(0)
}

#[cfg(windows)]
pub fn path_dev_id(path: &Path) -> u64 {
    let norm = crate::platform::normalize_for_match(path);
    let prefix = match norm.components().next() {
        Some(std::path::Component::Prefix(p)) => p.as_os_str().to_string_lossy().to_ascii_uppercase(),
        _ => return 0,
    };
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in prefix.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    if hash == 0 { 1 } else { hash }
}

/// 单个挂载点容量（Unix 通过 POSIX statvfs 与 macOS APFS `df` 完全对齐；Windows 通过 sysinfo 盘符卷查询）
#[cfg(unix)]
pub fn disk_usage(path: &Path) -> Option<DiskUsage> {
    let (total_bytes, used_bytes, available_bytes, _ro) = statvfs_raw(path)?;
    let dev_id = path_dev_id(path);
    let is_primary = path == Path::new("/");
    let name = if is_primary {
        detect_root_volume_name()
    } else {
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string())
    };

    Some(DiskUsage {
        name,
        mount_point: path.to_path_buf(),
        dev_id,
        total_bytes,
        used_bytes,
        available_bytes,
        is_primary,
    })
}

/// 枚举所有真实可写的数据卷（自动过滤 macOS 系统卷/Recovery/只读 DMG/OrbStack 虚拟卷与 Linux tmpfs/overlay）
#[cfg(unix)]
pub fn list_disks() -> Vec<DiskUsage> {
    let mut results = Vec::new();
    let mut seen_devs: HashSet<u64> = HashSet::new();

    // 1. 始终优先加入主系统卷 `/`
    if let Some(root) = disk_usage(Path::new("/")) {
        seen_devs.insert(root.dev_id);
        results.push(root);
    }

    // 2. 通过 sysinfo::Disks 发现其余外接盘与独立数据卷
    let disks = Disks::new_with_refreshed_list();
    for d in disks.list() {
        let mount = d.mount_point();
        let fs_type = d.file_system().to_string_lossy().to_ascii_lowercase();

        if should_skip_mount(mount, &fs_type, d.is_read_only()) {
            continue;
        }

        let Some((total_bytes, used_bytes, available_bytes, is_ro)) = statvfs_raw(mount) else {
            continue;
        };
        if is_ro || total_bytes < MIN_REAL_DISK_BYTES {
            continue;
        }

        let dev_id = path_dev_id(mount);
        if dev_id == 0 || !seen_devs.insert(dev_id) {
            continue;
        }

        let raw_name = d.name().to_string_lossy().trim().to_string();
        let name = if !raw_name.is_empty() && !raw_name.starts_with("/dev/") {
            raw_name
        } else {
            mount
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| mount.display().to_string())
        };

        results.push(DiskUsage {
            name,
            mount_point: mount.to_path_buf(),
            dev_id,
            total_bytes,
            used_bytes,
            available_bytes,
            is_primary: false,
        });
    }

    // 主盘始终排第一，其余按总容量降序
    results.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| b.total_bytes.cmp(&a.total_bytes))
    });
    results
}

#[cfg(unix)]
fn should_skip_mount(mount: &Path, fs_type: &str, is_read_only: bool) -> bool {
    if is_read_only || mount == Path::new("/") {
        return true;
    }
    let s = mount.to_string_lossy();

    // 过滤虚拟/网络/内存文件系统
    let ignored_fs = [
        "devfs", "autofs", "tmpfs", "devtmpfs", "proc", "sysfs", "overlay", "squashfs",
        "cgroup", "cgroup2", "fuse", "macfuse", "osxfuse", "smbfs", "nfs", "afpfs", "webdav",
    ];
    if ignored_fs.iter().any(|bad| fs_type.starts_with(bad)) {
        return true;
    }

    // macOS 内部系统卷、恢复分区、时间机器备份、容器虚拟挂载
    if s.starts_with("/System/Volumes")
        || s.starts_with("/dev")
        || s.starts_with("/private/var/vm")
        || s == "/Volumes/Recovery"
        || s == "/Volumes/Preboot"
        || s == "/Volumes/VM"
        || s == "/Volumes/Update"
        || is_time_machine_mount(&s)
        || s.starts_with("/Users/")
    {
        return true;
    }

    // Linux 系统与 snap 虚拟挂载
    if s.starts_with("/proc")
        || s.starts_with("/sys")
        || s.starts_with("/run")
        || s.starts_with("/snap")
        || s.starts_with("/boot")
    {
        return true;
    }

    false
}

#[cfg(unix)]
fn is_time_machine_mount(mount: &str) -> bool {
    let lower = mount.to_ascii_lowercase();
    lower.starts_with("/volumes/.timemachine")
        || lower.starts_with("/volumes/time machine")
        || lower.starts_with("/volumes/timemachine")
}

/// 在 macOS 上解析 `/` 对应的友好卷名（如 "Macintosh HD"）
#[cfg(unix)]
fn detect_root_volume_name() -> String {
    #[cfg(target_os = "macos")]
    {
        if let Ok(rd) = fs::read_dir("/Volumes") {
            for entry in rd.flatten() {
                let p = entry.path();
                if let Ok(target) = fs::read_link(&p)
                    && target == Path::new("/")
                {
                    return entry.file_name().to_string_lossy().into_owned();
                }
            }
        }
        "Macintosh HD".to_string()
    }
    #[cfg(not(target_os = "macos"))]
    {
        "/".to_string()
    }
}

#[cfg(unix)]
fn statvfs_raw(path: &Path) -> Option<(u64, u64, u64, bool)> {
    let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if rc != 0 {
        return None;
    }

    let frsize = if stat.f_frsize > 0 {
        stat.f_frsize as u64
    } else {
        stat.f_bsize as u64
    };
    let total_bytes = (stat.f_blocks as u64).saturating_mul(frsize);
    let available_bytes = (stat.f_bavail as u64).saturating_mul(frsize);
    let used_bytes = total_bytes.saturating_sub(available_bytes);
    let is_ro = (stat.f_flag & (libc::ST_RDONLY as libc::c_ulong)) != 0;

    Some((total_bytes, used_bytes, available_bytes, is_ro))
}

#[cfg(windows)]
pub fn disk_usage(path: &Path) -> Option<DiskUsage> {
    let target_dev = path_dev_id(path);
    let disks = list_disks();
    if target_dev != 0
        && let Some(found) = disks.iter().find(|d| d.dev_id == target_dev)
    {
        return Some(found.clone());
    }
    disks.into_iter().next()
}

#[cfg(windows)]
pub fn list_disks() -> Vec<DiskUsage> {
    let sys_drive = std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".to_string())
        .to_ascii_uppercase();
    let disks = Disks::new_with_refreshed_list();
    let mut results = Vec::new();
    let mut seen_devs: HashSet<u64> = HashSet::new();

    for d in disks.list() {
        if d.is_read_only() {
            continue;
        }
        let total_bytes = d.total_space();
        if total_bytes < MIN_REAL_DISK_BYTES {
            continue;
        }
        let mount = d.mount_point().to_path_buf();
        let dev_id = path_dev_id(&mount);
        if dev_id == 0 || !seen_devs.insert(dev_id) {
            continue;
        }
        let available_bytes = d.available_space();
        let used_bytes = total_bytes.saturating_sub(available_bytes);
        let mount_upper = mount.to_string_lossy().to_ascii_uppercase();
        let is_primary = mount_upper.starts_with(&sys_drive);
        let drive_tag = mount_upper.trim_end_matches('\\');
        let vol_label = d.name().to_string_lossy().trim().to_string();
        let name = if vol_label.is_empty() {
            format!("Local Disk ({drive_tag})")
        } else {
            format!("{vol_label} ({drive_tag})")
        };

        results.push(DiskUsage {
            name,
            mount_point: mount,
            dev_id,
            total_bytes,
            used_bytes,
            available_bytes,
            is_primary,
        });
    }

    if !results.is_empty() && !results.iter().any(|d| d.is_primary) {
        results[0].is_primary = true;
    }

    results.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| b.total_bytes.cmp(&a.total_bytes))
    });
    results
}

/// 根据路径列表返回涉及到的所有去重挂载卷（用于 Guard 多卷低水位监控）
pub fn monitored_disks_for_paths(extra_paths: &[PathBuf]) -> Vec<DiskUsage> {
    let all = list_disks();
    let mut wanted_devs: HashSet<u64> = HashSet::new();
    if let Some(root) = all.first() {
        wanted_devs.insert(root.dev_id);
    }
    for p in extra_paths {
        let dev = path_dev_id(p);
        if dev != 0 {
            wanted_devs.insert(dev);
        }
    }
    all.into_iter()
        .filter(|d| wanted_devs.contains(&d.dev_id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "macos")]
    fn primary_key_matches_writable_data() {
        let root = Path::new("/");
        for dir in [Path::new("/Users"), Path::new("/private/tmp")] {
            if path_dev_id(root) == path_dev_id(dir) {
                assert!(volume_matches(dir, &volume_key(root)));
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn filters_system_and_virtual_mounts() {
        assert!(should_skip_mount(Path::new("/System/Volumes/Data"), "apfs", false));
        assert!(should_skip_mount(Path::new("/Volumes/Recovery"), "apfs", false));
        assert!(should_skip_mount(Path::new("/Users/alice/OrbStack"), "fuse", false));
        assert!(should_skip_mount(Path::new("/Volumes/Installer"), "apfs", true));
        assert!(should_skip_mount(Path::new("/Volumes/TimeMachine"), "apfs", false));
        assert!(should_skip_mount(Path::new("/Volumes/TimeMachine-Backup"), "apfs", false));
        assert!(should_skip_mount(Path::new("/Volumes/Time Machine Backups"), "apfs", false));
        assert!(!should_skip_mount(Path::new("/Volumes/Timeseries"), "apfs", false));
        assert!(!should_skip_mount(Path::new("/Volumes/WorkSSD"), "apfs", false));
        assert!(!should_skip_mount(Path::new("/mnt/data"), "ext4", false));
    }

    #[test]
    fn list_disks_finds_primary_volume() {
        let disks = list_disks();
        assert!(!disks.is_empty());
        assert!(disks[0].is_primary);
        #[cfg(unix)]
        assert_eq!(disks[0].mount_point, Path::new("/"));
        assert!(disks[0].total_bytes > 0);
    }
}
