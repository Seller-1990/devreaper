use chrono::Utc;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// 纯 Rust 解析 site-packages/*.dist-info/METADATA 导出依赖冻结清单。
/// 不执行目标环境内的 Python 进程：更快、更安全，且对“底层解释器已丢失”的损坏环境同样有效！
pub fn backup_python_deps(
    env_path: &Path,
    backup_dir: &Path,
    env_name: &str,
) -> Result<Option<PathBuf>, String> {
    let packages = collect_installed_python_packages(env_path);
    if packages.is_empty() {
        return Ok(None);
    }

    fs::create_dir_all(backup_dir).map_err(|e| format!("创建依赖备份目录失败: {e}"))?;
    let safe_name: String = env_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let ts = Utc::now().format("%Y%m%d-%H%M%S");
    let out_path = backup_dir.join(format!("{safe_name}-{ts}.requirements.txt"));

    let mut content = format!(
        "# Exported by devreaper before cleaning {}\n# Total packages: {}\n",
        env_path.display(),
        packages.len()
    );
    for (name, ver) in packages {
        content.push_str(&format!("{name}=={ver}\n"));
    }

    fs::write(&out_path, content).map_err(|e| format!("写入依赖备份失败: {e}"))?;
    Ok(Some(out_path))
}

pub fn collect_installed_python_packages(env_path: &Path) -> BTreeMap<String, String> {
    let mut pkgs = BTreeMap::new();
    let mut site_dirs = Vec::new();
    // Windows venv layout: <venv>/Lib/site-packages
    let win_sp = env_path.join("Lib").join("site-packages");
    if win_sp.is_dir() {
        site_dirs.push(win_sp);
    }
    // Unix venv layout: <venv>/lib/python3.x/site-packages
    if let Ok(rd) = fs::read_dir(env_path.join("lib")) {
        for py_entry in rd.flatten() {
            let sp = py_entry.path().join("site-packages");
            if sp.is_dir() {
                site_dirs.push(sp);
            }
        }
    }

    for sp in site_dirs {
        let Ok(sp_rd) = fs::read_dir(&sp) else {
            continue;
        };
        for item in sp_rd.flatten() {
            let p = item.path();
            let fname = item.file_name();
            let fname_str = fname.to_string_lossy();
            let meta_path = if fname_str.ends_with(".dist-info") {
                p.join("METADATA")
            } else if fname_str.ends_with(".egg-info") {
                if p.is_dir() { p.join("PKG-INFO") } else { p }
            } else {
                continue;
            };

            if let Ok(raw) = fs::read_to_string(&meta_path) {
                let mut name: Option<String> = None;
                let mut version: Option<String> = None;
                for line in raw.lines().take(30) {
                    if line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.strip_prefix("Name:") {
                        name = Some(v.trim().to_string());
                    } else if let Some(v) = line.strip_prefix("Version:") {
                        version = Some(v.trim().to_string());
                    }
                    if name.is_some() && version.is_some() {
                        break;
                    }
                }
                if let (Some(n), Some(v)) = (name, version) {
                    pkgs.insert(n, v);
                }
            }
        }
    }

    pkgs
}
