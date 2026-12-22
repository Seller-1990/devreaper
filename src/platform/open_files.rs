use crate::platform::normalize_for_match;
use std::collections::{HashMap, HashSet};
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
#[cfg(unix)]
use std::process::Command;

/// 一次性批量读取当前用户进程已打开的文件路径映射，避免对几百个目录重复起进程
#[derive(Debug, Default, Clone)]
pub struct OpenFileSnapshot {
    /// 归一化路径 -> 打开它的 PID 集合
    open_paths: Vec<(PathBuf, u32)>,
}

impl OpenFileSnapshot {
    pub fn capture_current_user() -> Self {
        #[cfg(unix)]
        {
            let uid = unsafe { libc::geteuid() };
            let self_pid = std::process::id();

            let output = Command::new("lsof")
                .args(["-u", &uid.to_string(), "-n", "-P", "-F", "pn"])
                .output();

            let Ok(out) = output else {
                return Self::default();
            };

            let text = String::from_utf8_lossy(&out.stdout);
            let mut current_pid: u32 = 0;
            let mut open_paths = Vec::with_capacity(2048);

            for line in text.lines() {
                if let Some(pid_str) = line.strip_prefix('p') {
                    current_pid = pid_str.parse::<u32>().unwrap_or(0);
                } else if let Some(path_str) = line.strip_prefix('n')
                    && current_pid != 0
                    && current_pid != self_pid
                    && path_str.starts_with('/')
                {
                    let norm = normalize_for_match(Path::new(path_str));
                    open_paths.push((norm, current_pid));
                }
            }

            Self { open_paths }
        }
        #[cfg(not(unix))]
        {
            // Windows 由操作系统在文件重命名/删除阶段原生强制校验句柄锁，且 ProcessSnapshot 已覆核运行中进程
            Self::default()
        }
    }

    /// 批量检查每个目标目录是否被任何进程打开文件
    pub fn pids_holding_targets(&self, targets: &[PathBuf]) -> HashMap<PathBuf, Vec<u32>> {
        if targets.is_empty() || self.open_paths.is_empty() {
            return HashMap::new();
        }
        // Look up just the file and its ancestors. Multiple original paths can
        // share a normalized name (e.g. /tmp and /private/tmp on macOS).
        let mut by_path: HashMap<PathBuf, Vec<&PathBuf>> = HashMap::new();
        for target in targets {
            by_path
                .entry(normalize_for_match(target))
                .or_default()
                .push(target);
        }

        let mut map: HashMap<&PathBuf, HashSet<u32>> = HashMap::new();
        for (open_path, pid) in &self.open_paths {
            for ancestor in open_path.ancestors() {
                if let Some(matches) = by_path.get(ancestor) {
                    for target in matches {
                        map.entry(target).or_default().insert(*pid);
                    }
                }
            }
        }

        map.into_iter()
            .map(|(k, set)| {
                let mut v: Vec<u32> = set.into_iter().collect();
                v.sort_unstable();
                (k.clone(), v)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_files_and_nested_targets_without_sibling_prefixes() {
        let file = PathBuf::from("/tmp/work/build/log");
        let snapshot = OpenFileSnapshot {
            open_paths: vec![
                (normalize_for_match(&file), 12),
                (normalize_for_match(&file), 12),
                (normalize_for_match(&file), 5),
                (normalize_for_match(&PathBuf::from("/tmp/worker/log")), 8),
            ],
        };
        let targets = [
            PathBuf::from("/tmp/work"),
            PathBuf::from("/tmp/work/build"),
            file,
            PathBuf::from("/tmp/wor"),
            PathBuf::from("/private/tmp/work"),
        ];
        let hits = snapshot.pids_holding_targets(&targets);
        for target in &targets[..3] {
            assert_eq!(hits[target], [5, 12]);
        }
        assert!(!hits.contains_key(&targets[3]));
        #[cfg(target_os = "macos")]
        assert_eq!(hits[&targets[4]], [5, 12]);
    }
}
