//! APFS capacity is shared at the container level. This metadata is for the
//! combined storage gauge only. Never use it to authorize a file operation.
use super::{DiskUsage, StorageSummary, volume_key};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Serialize)]
pub(crate) struct Capacity {
    group: String,
    drives: Vec<String>,
    total_bytes: u64,
    available_bytes: u64,
    quota_bytes: u64,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
struct Inventory {
    containers: Vec<Container>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Container {
    container_reference: String,
    capacity_ceiling: u64,
    capacity_free: u64,
    physical_stores: Vec<Store>,
    volumes: Vec<Volume>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Store {
    device_identifier: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Volume {
    device_identifier: String,
    #[serde(default)]
    capacity_quota: u64,
}

// Keep the synthesized disk number for APFS volumes (disk5s2) and boot
// snapshots (disk3s1s1). Physical store identifiers use the same syntax.
fn parent_disk(device: &str) -> Option<&str> {
    let suffix = device.strip_prefix("disk")?;
    if !suffix
        .split('s')
        .all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    Some(&device[.."disk".len() + suffix.split('s').next()?.len()])
}

struct Mount<'a> {
    disk: &'a DiskUsage,
    device: String,
    container: String,
}

fn apfs_mount(disk: &DiskUsage) -> Option<Mount<'_>> {
    let path = CString::new(disk.mount_point.as_os_str().as_bytes()).ok()?;
    // Zero the unused tail of the fixed-length name buffers before reading them.
    let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let fs = stat.f_fstypename.map(|c| c as u8);
    if CStr::from_bytes_until_nul(&fs).ok()?.to_bytes() != b"apfs" {
        return None;
    }
    let source = stat.f_mntfromname.map(|c| c as u8);
    let device = CStr::from_bytes_until_nul(&source)
        .ok()?
        .to_str()
        .ok()?
        .strip_prefix("/dev/")?;
    Some(Mount {
        disk,
        device: device.to_owned(),
        container: parent_disk(device)?.to_owned(),
    })
}

fn inventory() -> Option<Inventory> {
    let mut source = Command::new("/usr/sbin/diskutil")
        .args(["apfs", "list", "-plist"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let input = source.stdout.take()?;
    // Drain the pipe while diskutil runs, including on hosts with many volumes.
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let output = Command::new("/usr/bin/plutil")
            .args(["-convert", "json", "-o", "-", "--", "-"])
            .stdin(input)
            .output();
        let _ = tx.send(output);
    });
    let Ok(Ok(json)) = rx.recv_timeout(Duration::from_secs(3)) else {
        let _ = source.kill();
        let _ = source.wait();
        return None;
    };
    if !source.wait().ok()?.success() || !json.status.success() {
        return None;
    }
    serde_json::from_slice(&json.stdout).ok()
}

#[derive(Default)]
struct Cache {
    mounts: Vec<(String, String, u64)>,
    fetched: Option<Instant>,
    pending: Option<Receiver<Option<Inventory>>>,
    data: Inventory,
}

impl Cache {
    fn read(&mut self, mounts: &[Mount<'_>]) -> &Inventory {
        let keys = mounts
            .iter()
            .map(|m| {
                (
                    volume_key(&m.disk.mount_point),
                    m.device.clone(),
                    m.disk.total_bytes,
                )
            })
            .collect::<Vec<_>>();
        if self.mounts != keys {
            *self = Self {
                mounts: keys,
                ..Self::default()
            };
        }
        // statvfs provides fresh free bytes unless all visible volumes in
        // a container are limited by quotas.
        let ttl = if self.data.containers.is_empty() {
            Duration::from_secs(30)
        } else if self.data.containers.iter().any(|c| {
            let max = mounts
                .iter()
                .filter(|m| m.container == c.container_reference)
                .map(|m| m.disk.total_bytes)
                .max();
            max.is_some_and(|total| total < c.capacity_ceiling)
        }) {
            Duration::from_secs(10)
        } else {
            Duration::from_secs(300)
        };
        let mut wait = Duration::ZERO;
        if self.pending.is_none() && self.fetched.is_none_or(|t| t.elapsed() >= ttl) {
            let (tx, rx) = mpsc::channel();
            thread::spawn(move || {
                let _ = tx.send(inventory());
            });
            self.pending = Some(rx);
            if self.fetched.is_none() {
                wait = Duration::from_millis(600);
            }
        }
        if let Some(rx) = &self.pending {
            match rx.recv_timeout(wait) {
                Err(RecvTimeoutError::Timeout) => {}
                result => {
                    self.fetched = Some(Instant::now());
                    self.pending = None;
                    if let Ok(Some(data)) = result {
                        self.data = data;
                    }
                }
            }
        }
        &self.data
    }
}

pub(crate) fn capacities(disks: &[DiskUsage]) -> HashMap<u64, Capacity> {
    static CACHE: std::sync::LazyLock<Mutex<Cache>> = std::sync::LazyLock::new(Mutex::default);
    if disks.len() < 2 {
        return HashMap::new();
    }
    let mounts: Vec<_> = disks.iter().filter_map(apfs_mount).collect();
    if mounts.is_empty() {
        return HashMap::new();
    }
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    group(&mounts, cache.read(&mounts))
}

fn group(mounts: &[Mount<'_>], inventory: &Inventory) -> HashMap<u64, Capacity> {
    let mut result = HashMap::new();
    for m in mounts {
        let container = inventory
            .containers
            .iter()
            .find(|c| c.container_reference == m.container);
        // In a sandbox diskutil may be unavailable. Even then the mounted APFS
        // devices identify siblings. Count one visible capacity, never their sum.
        let largest = mounts
            .iter()
            .filter(|other| other.container == m.container)
            .map(|other| other.disk)
            .max_by_key(|d| (d.total_bytes, d.available_bytes))
            .unwrap_or(m.disk);
        let mut capacity = Capacity {
            group: format!("apfs:{}", m.container),
            drives: vec![],
            total_bytes: largest.total_bytes,
            available_bytes: largest.available_bytes,
            quota_bytes: 0,
        };
        if let Some(c) = container {
            capacity.drives = c
                .physical_stores
                .iter()
                .map(|s| parent_disk(&s.device_identifier).map(str::to_owned))
                .collect::<Option<_>>()
                .unwrap_or_default();
            if c.capacity_ceiling > largest.total_bytes {
                capacity.total_bytes = c.capacity_ceiling;
                capacity.available_bytes = c.capacity_free;
            }
            if let Some(v) = c.volumes.iter().find(|v| v.device_identifier == m.device) {
                capacity.quota_bytes = v.capacity_quota;
            }
        }
        result.insert(m.disk.dev_id, capacity);
    }
    result
}

pub(crate) fn summarize(disks: &[DiskUsage], groups: &HashMap<u64, Capacity>) -> StorageSummary {
    let mut totals = StorageSummary::default();
    let mut seen = HashSet::new();
    let mut drives = HashSet::new();
    let mut known = !disks.is_empty();
    for disk in disks {
        if let Some(capacity) = groups.get(&disk.dev_id) {
            // Independent containers on the same device still have separate capacity.
            if seen.insert(&capacity.group) {
                totals.add(capacity.total_bytes, capacity.available_bytes);
            }
            known &= !capacity.drives.is_empty();
            drives.extend(&capacity.drives);
        } else {
            known = false;
            totals.add(disk.total_bytes, disk.available_bytes);
        }
    }
    totals.drive_count = known.then_some(drives.len());
    totals
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(id: u64, total: u64, free: u64) -> DiskUsage {
        DiskUsage {
            name: format!("Volume{id}"),
            mount_point: format!("/Volumes/V{id}").into(),
            dev_id: id,
            total_bytes: total,
            used_bytes: total - free,
            available_bytes: free,
            is_primary: false,
        }
    }

    fn mount<'a>(disk: &'a DiskUsage, device: &str) -> Mount<'a> {
        Mount {
            disk,
            device: device.into(),
            container: parent_disk(device).unwrap().into(),
        }
    }

    fn fixture() -> Inventory {
        serde_json::from_str(
            r#"{"Containers":[{
            "ContainerReference":"disk5", "CapacityCeiling":1000, "CapacityFree":900,
            "PhysicalStores":[{"DeviceIdentifier":"disk4s2"}],
            "Volumes":[{"DeviceIdentifier":"disk5s1","CapacityQuota":0},
                       {"DeviceIdentifier":"disk5s2","CapacityQuota":300},
                       {"DeviceIdentifier":"disk5s3","CapacityQuota":200}]
        }]}"#,
        )
        .unwrap()
    }

    #[test]
    fn snapshots_and_siblings_share_only_their_own_container() {
        assert_eq!(parent_disk("disk13s1s1"), Some("disk13"));
        assert_eq!(parent_disk("disk13s5"), Some("disk13"));
        assert_eq!(parent_disk("disk13"), Some("disk13"));
        for invalid in ["disk", "disk0s", "disk0ss1", "dev1", "disk1-work"] {
            assert_eq!(parent_disk(invalid), None);
        }
        let root = disk(1, 1000, 400);
        let data = disk(2, 1000, 870);
        let quota = disk(3, 300, 299);
        let mounts = [
            mount(&root, "disk3s1s1"),
            mount(&quota, "disk5s2"),
            mount(&data, "disk5s1"),
        ];
        let groups = group(&mounts, &fixture());
        assert_ne!(groups[&1].group, groups[&2].group);
        assert_eq!(groups[&2].group, groups[&3].group);
        assert_eq!(groups[&3].drives, ["disk4"]);
        assert_eq!(groups[&3].quota_bytes, 300);
        assert_eq!(groups[&2].quota_bytes, 0);
        assert_eq!(groups[&3].available_bytes, 870);
        assert_eq!(groups[&3].total_bytes, 1000);
        let fallback = group(&mounts, &Inventory::default());
        assert_eq!(fallback[&2].group, fallback[&3].group);
        assert_eq!(fallback[&3].total_bytes, 1000);
        assert!(fallback[&3].drives.is_empty());
        let disks = [root, data, quota];
        for capacities in [&groups, &fallback] {
            let total = summarize(&disks, capacities);
            assert_eq!((total.total_bytes, total.available_bytes), (2000, 1270));
            assert_eq!(total.drive_count, None);
        }
        let mut groups = groups;
        groups.get_mut(&1).unwrap().drives = vec!["disk0".into()];
        assert_eq!(summarize(&disks, &groups).drive_count, Some(2));
        groups.get_mut(&1).unwrap().drives = vec!["disk4".into()];
        let partitioned = summarize(&disks, &groups);
        assert_eq!(partitioned.drive_count, Some(1));
        assert_eq!(partitioned.total_bytes, 2000);
    }

    #[test]
    fn quota_only_mounts_read_the_container_instead_of_summing_or_taking_max_quota() {
        let a = disk(1, 300, 260);
        let b = disk(2, 200, 180);
        let mounts = [mount(&a, "disk5s2"), mount(&b, "disk5s3")];
        let groups = group(&mounts, &fixture());
        let summary = summarize(&[a, b], &groups);
        assert_eq!((summary.total_bytes, summary.available_bytes), (1000, 900));
        for capacity in groups.values() {
            assert_eq!(capacity.total_bytes, 1000);
            assert_eq!(capacity.available_bytes, 900);
        }
    }
}
