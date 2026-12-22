use crate::config::{Config, shorten_home};
use crate::domain::format_bytes;
use crate::i18n::{is_zh, tr};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) const DEFAULT_KEEP_EXTS: &[&str] = &[
    "md", "txt", "json", "jsonl", "csv", "tsv", "yaml", "yml", "toml", "py", "rs", "js", "ts",
    "sh", "sql", "png", "jpg", "jpeg", "svg", "pdf", "log",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LargeFileEntry {
    pub rel_path: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveSourceInfo {
    pub path: PathBuf,
    pub total_bytes: u64,
    pub file_count: u64,
    pub largest_files: Vec<LargeFileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreservedFile {
    pub rel_path: String,
    pub size_bytes: u64,
    pub source_index: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveManifest {
    pub id: String,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub archive_dir: PathBuf,
    pub note: String,
    pub git_branch: Option<String>,
    pub git_commit: Option<String>,
    pub git_dirty: Option<bool>,
    pub sources: Vec<ArchiveSourceInfo>,
    pub preserved_files: Vec<PreservedFile>,
    pub skipped_large_count: usize,
    pub skipped_large_bytes: u64,
    pub total_source_bytes: u64,
    pub total_preserved_bytes: u64,
    pub reaped_bytes: u64,
    pub reaped_quarantine_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<crate::task::TaskRecord>,
}

#[derive(Debug, Clone)]
pub struct ArchiveCreateOptions {
    pub name: String,
    pub sources: Vec<PathBuf>,
    pub out_dir: Option<PathBuf>,
    pub summary_markdown: Option<String>,
    pub note: String,
    pub max_copy_bytes: u64,
    pub max_total_copy_bytes: u64,
    pub extra_extensions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveSearchHit {
    pub manifest: ArchiveManifest,
    pub matched_in: Vec<String>,
    pub snippet: Option<String>,
}

/// 确定性实验归档管理器：自动保全关键小成果文件 + 完整大文件清册 + Git 上下文 + 拼装结构化 `ARCHIVE.md`
#[derive(Debug, Clone)]
pub struct ArchiveStore {
    root_dir: PathBuf,
}

impl ArchiveStore {
    pub fn default_store() -> Self {
        Self::new(Config::archives_dir())
    }

    pub fn new(root_dir: PathBuf) -> Self {
        Self { root_dir }
    }

    fn index_dir(&self) -> PathBuf {
        self.root_dir.join(".index")
    }

    pub fn create_archive(
        &self,
        opts: ArchiveCreateOptions,
        now: DateTime<Utc>,
    ) -> Result<ArchiveManifest, String> {
        if opts.sources.is_empty() {
            return Err(tr(
                "至少需要提供一个 `--from <路径>` 源目录或文件",
                "At least one `--from <path>` source is required",
            )
            .to_string());
        }
        let slug = sanitize_slug(&opts.name);
        let id = format!("{}-{}", now.format("%Y%m%d-%H%M%S"), slug);

        let archive_dir = match opts.out_dir {
            Some(custom) => std::path::absolute(custom).map_err(|e| e.to_string())?,
            None => self.root_dir.join(&id),
        };
        if archive_dir.exists() {
            return Err(format!("归档目标目录已存在: {}", archive_dir.display()));
        }

        let mut canonical_sources: Vec<PathBuf> = Vec::new();
        for src in &opts.sources {
            let meta = fs::symlink_metadata(src).map_err(|e| format!("{}: {e}", src.display()))?;
            if !meta.is_file() && !meta.is_dir() {
                return Err(format!("{} {}", tr("请选择实际文件或目录", "Select a regular file or directory"), src.display()));
            }
            let path = fs::canonicalize(src).map_err(|e| e.to_string())?;
            if canonical_sources.iter().any(|other| path.starts_with(other) || other.starts_with(&path)) {
                return Err(tr("归档源路径重复或互相包含", "Overlapping archive sources").into());
            }
            canonical_sources.push(path);
        }

        // A subsequent reap moves entire source folders. Keep the archive
        // outside those folders, even when a parent is a symlink.
        let parent = archive_dir.parent().ok_or("Invalid archive destination")?;
        let outside_sources = |dir: &Path| -> Result<(), String> {
            let actual = fs::canonicalize(dir).map_err(|e| e.to_string())?;
            if canonical_sources.iter().any(|src| actual.starts_with(src)) {
                return Err(tr("请将归档保存到源目录之外", "Save the archive outside the source folder").into());
            }
            Ok(())
        };
        if let Some(ancestor) = parent.ancestors().find(|p| p.exists()) {
            outside_sources(ancestor)?;
        }
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        outside_sources(parent)?;
        fs::create_dir(&archive_dir).map_err(|e| e.to_string())?;
        let artifacts_dir = archive_dir.join("artifacts");
        fs::create_dir(&artifacts_dir).map_err(|e| e.to_string())?;

        let mut allowed_exts: HashSet<String> = DEFAULT_KEEP_EXTS
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        for ext in &opts.extra_extensions {
            let cleaned = ext.trim().trim_start_matches('.').to_lowercase();
            if !cleaned.is_empty() {
                allowed_exts.insert(cleaned);
            }
        }

        let mut sources_info = Vec::new();
        let mut preserved_files = Vec::new();
        let mut skipped_large_count = 0usize;
        let mut skipped_large_bytes = 0u64;
        let mut total_source_bytes = 0u64;
        let mut total_preserved_bytes = 0u64;

        for (src_idx, src_path) in canonical_sources.iter().enumerate() {
            let src_label = format!(
                "{:02}-{}",
                src_idx + 1,
                sanitize_slug(
                    src_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("source")
                )
            );
            let mut src_total_bytes = 0u64;
            let mut src_file_count = 0u64;
            let mut all_files: Vec<(PathBuf, PathBuf, u64)> = Vec::new();

            collect_real_files(src_path, &mut all_files)
                .map_err(|e| format!("{}: {e}", src_path.display()))?;
            for (abs_file, rel_file, sz) in &all_files {
                src_total_bytes = src_total_bytes.saturating_add(*sz);
                src_file_count += 1;

                let ext = abs_file
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_lowercase)
                    .unwrap_or_default();
                let ext_ok = allowed_exts.contains(&ext);
                let size_ok = *sz <= opts.max_copy_bytes
                    && total_preserved_bytes.saturating_add(*sz) <= opts.max_total_copy_bytes;

                if ext_ok && size_ok {
                    let rel_dest = PathBuf::from(&src_label).join(rel_file);
                    let dest_abs = artifacts_dir.join(&rel_dest);
                    if let Some(parent) = dest_abs.parent() {
                        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
                    }
                    let copied = fs::copy(abs_file, &dest_abs)
                        .map_err(|e| format!("{}: {e}", abs_file.display()))?;
                    if copied != *sz {
                        return Err(format!("{} {}", tr("归档期间文件大小发生变化", "File size changed while archiving"), abs_file.display()));
                    }
                    total_preserved_bytes = total_preserved_bytes.saturating_add(copied);
                    preserved_files.push(PreservedFile {
                        rel_path: format!("artifacts/{}", rel_dest.display()),
                        size_bytes: copied,
                        source_index: src_idx,
                    });
                } else if *sz > opts.max_copy_bytes || (ext_ok && !size_ok) {
                    skipped_large_count += 1;
                    skipped_large_bytes = skipped_large_bytes.saturating_add(*sz);
                }
            }

            // 记录体积最大的前 20 个文件作为清册（即使原大文件释放后仍可查证）
            all_files.sort_by_key(|item| std::cmp::Reverse(item.2));
            let largest_files: Vec<LargeFileEntry> = all_files
                .into_iter()
                .take(20)
                .map(|(_, rel, sz)| LargeFileEntry {
                    rel_path: rel.display().to_string(),
                    size_bytes: sz,
                })
                .collect();

            total_source_bytes = total_source_bytes.saturating_add(src_total_bytes);
            sources_info.push(ArchiveSourceInfo {
                path: src_path.clone(),
                total_bytes: src_total_bytes,
                file_count: src_file_count,
                largest_files,
            });
        }

        let (git_branch, git_commit, git_dirty) = detect_git_context();

        let manifest = ArchiveManifest {
            id: id.clone(),
            name: opts.name.clone(),
            created_at: now,
            archive_dir: archive_dir.clone(),
            note: opts.note.clone(),
            git_branch,
            git_commit,
            git_dirty,
            sources: sources_info,
            preserved_files,
            skipped_large_count,
            skipped_large_bytes,
            total_source_bytes,
            total_preserved_bytes,
            reaped_bytes: 0,
            reaped_quarantine_ids: Vec::new(),
            task: None,
        };

        let md = render_archive_markdown(&manifest, opts.summary_markdown.as_deref());
        fs::write(archive_dir.join("ARCHIVE.md"), md)
            .map_err(|e| format!("写入 ARCHIVE.md 失败: {e}"))?;
        self.write_manifest_and_index(&manifest)?;

        Ok(manifest)
    }

    pub fn record_reaped(
        &self,
        manifest: &mut ArchiveManifest,
        reaped_bytes: u64,
        quarantine_ids: Vec<String>,
    ) -> Result<(), String> {
        manifest.reaped_bytes = manifest.reaped_bytes.saturating_add(reaped_bytes);
        manifest.reaped_quarantine_ids.extend(quarantine_ids);
        self.write_manifest_and_index(manifest)
    }

    pub(crate) fn write_manifest_and_index(&self, manifest: &ArchiveManifest) -> Result<(), String> {
        let json = serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())?;
        fs::write(manifest.archive_dir.join("manifest.json"), &json)
            .map_err(|e| format!("写入 manifest.json 失败: {e}"))?;

        // 统一写入索引目录，确保自定义 `--out` 归档也能被 `archive list/show` 查到
        let idx_dir = self.index_dir();
        fs::create_dir_all(&idx_dir).map_err(|e| format!("{}: {e}", idx_dir.display()))?;
        fs::write(idx_dir.join(format!("{}.json", manifest.id)), &json)
            .map_err(|e| format!("{}: {e}", idx_dir.display()))?;
        Ok(())
    }

    pub fn list_archives(&self) -> Vec<ArchiveManifest> {
        let mut by_id: std::collections::HashMap<String, ArchiveManifest> =
            std::collections::HashMap::new();

        // 1. 扫描索引文件（含自定义 `--out` 位置）
        if let Ok(rd) = fs::read_dir(self.index_dir()) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("json")
                    && let Ok(raw) = fs::read_to_string(&p)
                    && let Ok(m) = serde_json::from_str::<ArchiveManifest>(&raw)
                    && m.archive_dir.exists()
                {
                    by_id.insert(m.id.clone(), m);
                }
            }
        }

        // 2. 扫描默认归档目录下的子目录（兜底无索引文件的情况）
        if let Ok(rd) = fs::read_dir(&self.root_dir) {
            for entry in rd.flatten() {
                let dir = entry.path();
                if dir.is_dir() && dir.file_name().and_then(|n| n.to_str()) != Some(".index") {
                    let mp = dir.join("manifest.json");
                    if let Ok(raw) = fs::read_to_string(&mp)
                        && let Ok(m) = serde_json::from_str::<ArchiveManifest>(&raw)
                    {
                        by_id.entry(m.id.clone()).or_insert(m);
                    }
                }
            }
        }

        let mut list: Vec<ArchiveManifest> = by_id.into_values().collect();
        list.sort_by_key(|item| std::cmp::Reverse(item.created_at));
        list
    }

    pub fn load_archive(&self, id_or_prefix: &str) -> Result<(ArchiveManifest, String), String> {
        let needle = id_or_prefix.trim();
        let all = self.list_archives();
        let matched: Vec<_> = all
            .into_iter()
            .filter(|m| m.id == needle || m.id.starts_with(needle) || m.name == needle)
            .collect();
        let manifest = match matched.len() {
            0 => {
                return Err(tr("未找到匹配的归档记录", "No matching archive found").to_string());
            }
            1 => matched.into_iter().next().unwrap(),
            _ => {
                return Err(tr(
                    "归档 ID 前缀匹配到多条记录，请提供更长前缀",
                    "Ambiguous archive ID prefix",
                )
                .to_string());
            }
        };
        let md = fs::read_to_string(manifest.archive_dir.join("ARCHIVE.md"))
            .unwrap_or_else(|_| String::new());
        Ok((manifest, md))
    }

    /// 跨会话全文检索实验归档（匹配 ID、名称、备注、Git 分支、保全文件名及 ARCHIVE.md 内容）
    pub fn search_archives(&self, query: &str, limit: usize) -> Vec<ArchiveSearchHit> {
        let cap = limit.clamp(1, 50);
        let all = self.list_archives();
        let terms: Vec<String> = query
            .split_whitespace()
            .map(|t| t.trim().to_ascii_lowercase())
            .filter(|t| !t.is_empty())
            .collect();

        if terms.is_empty() {
            return all
                .into_iter()
                .take(cap)
                .map(|manifest| ArchiveSearchHit {
                    manifest,
                    matched_in: Vec::new(),
                    snippet: None,
                })
                .collect();
        }

        let mut hits = Vec::new();
        for manifest in all {
            let md =
                fs::read_to_string(manifest.archive_dir.join("ARCHIVE.md")).unwrap_or_default();
            let id_l = manifest.id.to_ascii_lowercase();
            let name_l = manifest.name.to_ascii_lowercase();
            let note_l = manifest.note.to_ascii_lowercase();
            let branch_l = manifest
                .git_branch
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase();
            let files_l = manifest
                .preserved_files
                .iter()
                .map(|f| f.rel_path.to_ascii_lowercase())
                .collect::<Vec<_>>()
                .join("\n");
            let md_l = md.to_ascii_lowercase();

            let all_match = terms.iter().all(|term| {
                id_l.contains(term)
                    || name_l.contains(term)
                    || note_l.contains(term)
                    || branch_l.contains(term)
                    || files_l.contains(term)
                    || md_l.contains(term)
            });
            if !all_match {
                continue;
            }

            let mut matched_in = Vec::new();
            if terms.iter().any(|t| name_l.contains(t) || id_l.contains(t)) {
                matched_in.push("name".to_string());
            }
            if terms.iter().any(|t| note_l.contains(t)) {
                matched_in.push("note".to_string());
            }
            if terms.iter().any(|t| files_l.contains(t)) {
                matched_in.push("artifacts".to_string());
            }
            let mut snippet = None;
            if terms.iter().any(|t| md_l.contains(t)) {
                matched_in.push("summary".to_string());
                for line in md.lines() {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let low = trimmed.to_ascii_lowercase();
                    if terms.iter().any(|t| low.contains(t)) {
                        let clipped: String = trimmed.chars().take(180).collect();
                        snippet = Some(clipped);
                        break;
                    }
                }
            }

            hits.push(ArchiveSearchHit {
                manifest,
                matched_in,
                snippet,
            });
            if hits.len() >= cap {
                break;
            }
        }
        hits
    }
}

fn collect_real_files(root: &Path, out: &mut Vec<(PathBuf, PathBuf, u64)>) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(root)?;
    if meta.is_file() {
        let rel = PathBuf::from(root.file_name().ok_or(std::io::ErrorKind::InvalidInput)?);
        out.push((root.to_path_buf(), rel, meta.len()));
        return Ok(());
    }
    if !meta.is_dir() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let p = entry.path();
            let ft = entry.file_type()?;
            if ft.is_dir() {
                stack.push(p);
            } else if ft.is_file() {
                let rel = p.strip_prefix(root).map_err(std::io::Error::other)?.to_path_buf();
                out.push((p, rel, entry.metadata()?.len()));
            }
        }
    }
    Ok(())
}

fn detect_git_context() -> (Option<String>, Option<String>, Option<bool>) {
    let branch = Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty());

    if branch.is_none() {
        return (None, None, None);
    }

    let commit = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty());

    let dirty = Command::new("git")
        .args(["status", "--porcelain"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty());

    (branch, commit, dirty)
}

fn sanitize_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "archive".to_string()
    } else {
        trimmed.chars().take(40).collect()
    }
}

fn render_archive_markdown(manifest: &ArchiveManifest, summary_md: Option<&str>) -> String {
    let local_time = manifest
        .created_at
        .with_timezone(&chrono::Local)
        .format("%Y-%m-%d %H:%M:%S");
    let git_line = match (&manifest.git_branch, &manifest.git_commit, manifest.git_dirty) {
        (Some(b), Some(c), Some(dirty)) => {
            format!("`{b}@{c}`{}", if dirty { " (dirty)" } else { "" })
        }
        (Some(b), None, _) => format!("`{b}` (no commits)"),
        _ => "N/A".to_string(),
    };

    let mut out = String::new();
    out.push_str(&format!("# Experiment Archive: {}\n\n", manifest.name));
    out.push_str(&format!("- **Archive ID**: `{}`\n", manifest.id));
    out.push_str(&format!("- **Created**: `{local_time}`\n"));
    out.push_str(&format!("- **Git Context**: {git_line}\n"));
    out.push_str(&format!(
        "- **Source Total Size**: {} ({} source path(s))\n",
        format_bytes(manifest.total_source_bytes),
        manifest.sources.len()
    ));
    out.push_str(&format!(
        "- **Preserved Small Artifacts**: {} ({} file(s))\n",
        format_bytes(manifest.total_preserved_bytes),
        manifest.preserved_files.len()
    ));
    out.push_str(&format!(
        "- **Skipped Large Files**: {} file(s) ({})\n",
        manifest.skipped_large_count,
        format_bytes(manifest.skipped_large_bytes)
    ));
    if !manifest.note.trim().is_empty() {
        out.push_str(&format!("- **Note**: {}\n", manifest.note.trim()));
    }

    out.push_str("\n---\n\n");
    if let Some(summary) = summary_md.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(summary);
        out.push('\n');
    } else if is_zh() {
        out.push_str("## 业务总结与复现信息（待补充）\n\n");
        out.push_str("### 1. 任务目标与最终结论\n- \n\n");
        out.push_str("### 2. 参数与核心指标对比\n- \n\n");
        out.push_str("### 3. 淘汰方案、边界条件与踩坑记录\n- \n\n");
        out.push_str("### 4. 复现命令与依赖/数据口径\n- \n\n");
        out.push_str("### 5. 保留的不可再生源数据路径\n- \n");
    } else {
        out.push_str("## Summary & Reproducibility (Fill In)\n\n");
        out.push_str("### 1. Objective & Conclusion\n- \n\n");
        out.push_str("### 2. Parameters & Metrics Comparison\n- \n\n");
        out.push_str("### 3. Rejected Approaches, Edge Cases & Pitfalls\n- \n\n");
        out.push_str("### 4. Reproduction Command & Data/Dependency Notes\n- \n\n");
        out.push_str("### 5. Protected Non-Reproducible Raw Data Paths\n- \n");
    }

    out.push_str("\n---\n\n## Preserved Small Artifacts\n\n");
    if manifest.preserved_files.is_empty() {
        out.push_str("_No small artifacts matched the copy filter._\n");
    } else {
        out.push_str("| Size | Preserved File |\n| ---: | :--- |\n");
        for f in manifest.preserved_files.iter().take(100) {
            out.push_str(&format!(
                "| {} | `{}` |\n",
                format_bytes(f.size_bytes),
                f.rel_path
            ));
        }
        if manifest.preserved_files.len() > 100 {
            out.push_str(&format!(
                "\n_... {} more preserved files listed in `manifest.json`._\n",
                manifest.preserved_files.len() - 100
            ));
        }
    }

    out.push_str("\n## Source Directories & Largest Files Inventory\n\n");
    for src in &manifest.sources {
        out.push_str(&format!(
            "### `{}` — {} ({} files)\n\n",
            shorten_home(&src.path),
            format_bytes(src.total_bytes),
            src.file_count
        ));
        if !src.largest_files.is_empty() {
            out.push_str("| Size | Relative Path |\n| ---: | :--- |\n");
            for lf in &src.largest_files {
                out.push_str(&format!(
                    "| {} | `{}` |\n",
                    format_bytes(lf.size_bytes),
                    lf.rel_path
                ));
            }
            out.push('\n');
        }
    }

    out
}
