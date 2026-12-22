use crate::config::Config;
use crate::domain::TmpRoot;
use crate::domain::tmp::TmpVolumeStats;
use crate::platform::disk::path_dev_id;
use crate::platform::{is_special_file, normalize_for_match, system_tmp_path};
use crate::scanner::size::{DirSize, SizeCache, measure_path};
use chrono::{DateTime, Utc};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct RawTmpEntry {
    pub name: String,
    pub path: PathBuf,
    pub root: TmpRoot,
    pub group_key: String,
    pub size: DirSize,
    pub modified_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Default)]
pub struct TmpScanOutput {
    pub entries: Vec<RawTmpEntry>,
    pub protected_count: usize,
    pub by_device: HashMap<u64, TmpVolumeStats>,
}

pub fn configured_tmp_roots(config: &Config) -> Vec<(TmpRoot, PathBuf)> {
    let mut roots = Vec::new();
    let mut seen = HashSet::new();

    if config.tmp.watch_private_tmp {
        let p = system_tmp_path();
        if p.is_dir() && seen.insert(normalize_for_match(&p)) {
            roots.push((TmpRoot::PrivateTmp, p));
        }
    }

    if config.tmp.watch_user_tmpdir {
        let user_vars: &[&str] = if cfg!(windows) {
            &["TMP", "TEMP", "TMPDIR"]
        } else {
            &["TMPDIR"]
        };
        for key in user_vars {
            if let Some(raw) = std::env::var_os(key).filter(|v| !v.is_empty()) {
                let p = normalize_for_match(&PathBuf::from(raw));
                if p.is_dir() && seen.insert(p.clone()) {
                    roots.push((TmpRoot::UserTmpDir, p));
                }
            }
        }
    }

    roots
}

pub fn scan_tmp_roots(config: &Config, size_cache: Option<&mut SizeCache>) -> TmpScanOutput {
    let mut protected_count = 0usize;
    let mut by_device = HashMap::<u64, TmpVolumeStats>::new();
    let mut candidates: Vec<(TmpRoot, String, PathBuf, Option<DateTime<Utc>>)> = Vec::new();

    for (root_kind, root_path) in configured_tmp_roots(config) {
        if crate::cleaner::safety::in_quarantine(&root_path) {
            continue;
        }
        let Ok(rd) = fs::read_dir(&root_path) else {
            continue;
        };
        let before = protected_count;
        for item in rd.flatten() {
            let path = item.path();
            let name = item.file_name().to_string_lossy().into_owned();

            let Ok(meta) = fs::symlink_metadata(&path) else {
                protected_count += 1;
                continue;
            };
            let ft = meta.file_type();

            // 铁律：绝不碰符号链接、Socket、命名管道、设备文件
            if ft.is_symlink() || is_special_file(&ft) {
                protected_count += 1;
                continue;
            }

            if name.eq_ignore_ascii_case(crate::cleaner::safety::EXTERNAL_VAULT)
                || config.is_tmp_protected_name(&name)
            {
                protected_count += 1;
                continue;
            }

            let modified_at = meta.modified().ok().map(DateTime::<Utc>::from);
            candidates.push((root_kind, name, path, modified_at));
        }
        by_device
            .entry(path_dev_id(&root_path))
            .or_default()
            .protected_count += protected_count - before;
    }

    let entries: Vec<RawTmpEntry> = if let Some(cache) = size_cache {
        let active_set: HashSet<PathBuf> = candidates.iter().map(|c| c.2.clone()).collect();
        cache.retain_existing(&active_set);
        let paths: Vec<PathBuf> = candidates.iter().map(|c| c.2.clone()).collect();
        let measured = cache.measure_batch_parallel(&paths);
        candidates
            .into_iter()
            .map(|(root, name, path, top_mtime)| {
                let size = measured.get(&path).copied().unwrap_or_default();
                let modified_at = size
                    .latest_mtime
                    .map(DateTime::<Utc>::from)
                    .or(top_mtime);
                let group_key = derive_tmp_group_key(&name);
                RawTmpEntry {
                    name,
                    path,
                    root,
                    group_key,
                    size,
                    modified_at,
                }
            })
            .collect()
    } else {
        candidates
            .into_par_iter()
            .map(|(root, name, path, top_mtime)| {
                let size = measure_path(&path);
                let modified_at = size
                    .latest_mtime
                    .map(DateTime::<Utc>::from)
                    .or(top_mtime);
                let group_key = derive_tmp_group_key(&name);
                RawTmpEntry {
                    name,
                    path,
                    root,
                    group_key,
                    size,
                    modified_at,
                }
            })
            .collect()
    };

    TmpScanOutput {
        entries,
        protected_count,
        by_device,
    }
}

const KNOWN_EXTENSIONS: &[&str] = &[
    "json", "jsonl", "parquet", "npz", "npy", "csv", "tsv", "txt", "log", "py", "sh", "rs",
    "js", "ts", "md", "toml", "yaml", "yml", "db", "sqlite", "sqlite3", "zip", "tar", "gz",
    "pdf", "png", "jpg", "jpeg", "svg", "html", "xml", "pid", "lock", "sock", "tmp",
];

/// 智能临时目录前缀聚类：将 `longteng-support.10IeImCZ`、`huilan21.nwwCURlp`、`fanbao-absorb-WGxaBU`
/// 归一化为易读的任务家族键（如 `longteng*`、`huilan*`、`fanbao*`）
pub fn derive_tmp_group_key(name: &str) -> String {
    let mut stem = name.trim();

    // 1. 剥离 mktemp 点号随机后缀，如 `.10IeImCZ` / `.IB7ClSw1`
    if let Some((left, ext)) = stem.rsplit_once('.')
        && !left.is_empty()
        && is_random_dot_suffix(ext)
    {
        stem = left;
    }

    // 2. 剥离普通文件扩展名用于前缀聚合（但保留单个文件名清晰度）
    if let Some((left, ext)) = stem.rsplit_once('.')
        && !left.is_empty()
        && KNOWN_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str())
    {
        stem = left;
    }

    // 3. 剥离末尾时间戳 `-20261210-063510` 或 `-20261210`
    stem = strip_trailing_timestamp(stem);

    // 4. 剥离短横线随机后缀，如 `-WGxaBU` / `-R5BSdkj2`
    if let Some((left, tail)) = stem.rsplit_once('-')
        && !left.is_empty()
        && is_random_dash_suffix(tail)
    {
        stem = left;
    }

    // 5. 提取任务家族名：
    //    - 多段短横线名（如 `longteng-support`、`fanbao-absorb`、`amber-recovery`）取首段
    //    - 末尾带轮次数字（如 `longteng19`、`huilan21`、`lt18`）去掉末尾数字
    let family = stem
        .split('-')
        .next()
        .filter(|first| first.len() >= 2)
        .unwrap_or(stem);

    let alpha_family = family.trim_end_matches(|c: char| c.is_ascii_digit());
    let final_key = if alpha_family.len() >= 2 {
        alpha_family
    } else {
        family
    };

    if final_key.is_empty() {
        name.to_string()
    } else if final_key != name {
        format!("{final_key}*")
    } else {
        final_key.to_string()
    }
}

fn is_random_dot_suffix(ext: &str) -> bool {
    if ext.len() < 6 || ext.len() > 16 {
        return false;
    }
    if KNOWN_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()) {
        return false;
    }
    ext.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn is_random_dash_suffix(tail: &str) -> bool {
    if tail.len() < 6 || tail.len() > 12 {
        return false;
    }
    if !tail.chars().all(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    let has_upper = tail.chars().any(|c| c.is_ascii_uppercase());
    let has_lower = tail.chars().any(|c| c.is_ascii_lowercase());
    let has_digit = tail.chars().any(|c| c.is_ascii_digit());
    // 典型 mktemp 随机码会有大小写混合或字母数字混合，避免误剥正常英文单词
    (has_upper && has_lower) || (has_digit && (has_upper || has_lower))
}

fn strip_trailing_timestamp(s: &str) -> &str {
    // 匹配 `-YYYYMMDD-HHMMSS` 或 `-YYYYMMDD`
    if s.len() > 16 {
        let bytes = s.as_bytes();
        let n = bytes.len();
        if bytes[n - 7] == b'-'
            && bytes[n - 16] == b'-'
            && bytes[n - 6..].iter().all(u8::is_ascii_digit)
            && bytes[n - 15..n - 7].iter().all(u8::is_ascii_digit)
        {
            return &s[..n - 16];
        }
    }
    if s.len() > 9 {
        let bytes = s.as_bytes();
        let n = bytes.len();
        if bytes[n - 9] == b'-' && bytes[n - 8..].iter().all(u8::is_ascii_digit) {
            return &s[..n - 9];
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clusters_real_ai_tmp_names() {
        assert_eq!(derive_tmp_group_key("longteng-support.10IeImCZ"), "longteng*");
        assert_eq!(derive_tmp_group_key("longteng19.IB7ClSw1"), "longteng*");
        assert_eq!(derive_tmp_group_key("lt19.6Tfn0ioA"), "lt*");
        assert_eq!(derive_tmp_group_key("lt22.DMPxBXQY"), "lt*");
        assert_eq!(derive_tmp_group_key("qyb.tp9bU53O"), "qyb*");
        assert_eq!(derive_tmp_group_key("ltpb.7YYPv6xS"), "ltpb*");
        assert_eq!(derive_tmp_group_key("huilan21.nwwCURlp"), "huilan*");
        assert_eq!(derive_tmp_group_key("huilan12.KUqv3qSo"), "huilan*");
        assert_eq!(derive_tmp_group_key("fanbao-absorb-WGxaBU"), "fanbao*");
        assert_eq!(
            derive_tmp_group_key("fanbao-accidental-uv-cache-20261210-063510"),
            "fanbao*"
        );
        assert_eq!(derive_tmp_group_key("amber-recovery-uv-cache"), "amber*");
        assert_eq!(derive_tmp_group_key("tivelo-open-exit.NJIGOaRw"), "tivelo*");
    }
}
