use crate::i18n::{is_zh, tr};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvKind {
    PythonVenv,
    Conda,
    Poetry,
    UvEnv,
    Pyenv,
    NodeModules,
    RustTarget,
    JavaBuild,
    FrontendCache,
    CmakeBuild,
    MakeBuild,
    DotnetBuild,
    DartBuild,
    SwiftBuild,
    XcodeBuild,
    ViteBuild,
    PythonCache,
    CocoaPods,
    PhpVendor,
    RubyBundle,
}

impl EnvKind {
    pub fn short_label(self) -> &'static str {
        match self {
            Self::PythonVenv => "venv",
            Self::Conda => "conda",
            Self::Poetry => "poetry",
            Self::UvEnv => "uv",
            Self::Pyenv => "pyenv",
            Self::NodeModules => "node",
            Self::RustTarget => "rust",
            Self::JavaBuild => "java",
            Self::FrontendCache => "web",
            Self::CmakeBuild => "cmake",
            Self::MakeBuild => "make",
            Self::DotnetBuild => "dotnet",
            Self::DartBuild => "dart",
            Self::SwiftBuild => "swift",
            Self::XcodeBuild => "xcode",
            Self::ViteBuild => "vite",
            Self::PythonCache => "py-cache",
            Self::CocoaPods => "pods",
            Self::PhpVendor => "php",
            Self::RubyBundle => "ruby",
        }
    }

    pub fn is_python(self) -> bool {
        matches!(
            self,
            Self::PythonVenv | Self::Conda | Self::Poetry | Self::UvEnv | Self::Pyenv
        )
    }

    pub fn is_build_artifact(self) -> bool {
        matches!(
            self,
            Self::RustTarget
                | Self::JavaBuild
                | Self::FrontendCache
                | Self::CmakeBuild
                | Self::MakeBuild
                | Self::DotnetBuild
                | Self::DartBuild
                | Self::SwiftBuild
                | Self::XcodeBuild
                | Self::ViteBuild
                | Self::PythonCache
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvStatus {
    OrphanOrBroken,
    Stale,
    Rebuildable,
    Active,
    Running,
    ReadOnly,
}

impl EnvStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => tr("运行中", "Running"),
            Self::ReadOnly => tr("仅统计", "Inventory only"),
            Self::Active => tr("活跃", "Active"),
            Self::Stale => tr("闲置", "Stale"),
            Self::Rebuildable => tr("可重建", "Rebuildable"),
            Self::OrphanOrBroken => tr("孤儿/损坏", "Orphan/Broken"),
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::Running => tr("● 运行", "● Run "),
            Self::ReadOnly => tr("◌ 仅统计", "◌ Info"),
            Self::Active => tr("◐ 活跃", "◐ Actv"),
            Self::Stale => tr("○ 闲置", "○ Stal"),
            Self::Rebuildable => tr("↻ 重建", "↻ Bld"),
            Self::OrphanOrBroken => tr("✕ 孤儿", "✕ Dead"),
        }
    }

    pub fn selected_by(self, statuses: &str) -> bool {
        statuses.split(',').any(|s| {
            matches!(
                (self, s.trim()),
                (Self::OrphanOrBroken, "orphan")
                    | (Self::Stale, "stale")
                    | (Self::Rebuildable, "rebuildable")
            )
        })
    }

    pub fn is_cleanable_by_default(self) -> bool {
        matches!(self, Self::OrphanOrBroken | Self::Stale | Self::Rebuildable)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessHit {
    pub pid: u32,
    pub name: String,
    pub cmd: String,
    pub rss_bytes: u64,
    pub paused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconstructInfo {
    pub has_manifest: bool,
    pub manifest_files: Vec<String>,
}

impl ReconstructInfo {
    pub fn summary(&self) -> String {
        if self.has_manifest {
            if is_zh() {
                format!("可重建 ({})", self.manifest_files.join(", "))
            } else {
                format!("Reconstructable ({})", self.manifest_files.join(", "))
            }
        } else {
            tr(
                "无依赖清单（清理前建议备份）",
                "No manifest (backup recommended before cleaning)",
            )
            .to_string()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnvEntry {
    pub id: String,
    pub kind: EnvKind,
    pub name: String,
    pub path: PathBuf,
    pub dev_id: u64,
    pub project_dir: Option<PathBuf>,
    pub size_bytes: u64,
    pub file_count: u64,
    pub status: EnvStatus,
    pub reasons: Vec<String>,
    pub active_pids: Vec<ProcessHit>,
    pub scheduled_refs: Vec<String>,
    pub last_active_at: Option<DateTime<Utc>>,
    pub reconstruct: ReconstructInfo,
}

impl EnvEntry {
    pub fn total_rss_bytes(&self) -> u64 {
        self.active_pids.iter().map(|p| p.rss_bytes).sum()
    }

    pub fn is_locked(&self) -> bool {
        matches!(self.status, EnvStatus::Running | EnvStatus::ReadOnly)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheCategory {
    #[default]
    Development,
    /// Shared tool repositories can contain locally published or edited dependencies.
    Shared,
    Ai,
    Container,
    /// Logical values from the Docker daemon can be inside a VM or even on a remote host.
    DockerEstimate,
}

/// Shared repositories have no cleanup command and never contribute to savings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheEntry {
    #[serde(default)]
    pub category: CacheCategory,
    /// Estimated eligible bytes. Zero for selective pruning with no reliable preview.
    #[serde(default)]
    pub cleanable_bytes: u64,
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub dev_id: u64,
    pub size_bytes: u64,
    pub file_count: u64,
    pub clean_hint: String,
    pub clean_cmd: Option<Vec<String>>,
}

impl CacheEntry {
    pub fn prune_only(hint: &str) -> bool {
        matches!(hint, "pnpm store prune" | "uv cache prune" | "brew cleanup")
    }

    pub fn estimate_label(&self) -> String {
        if self.category == CacheCategory::Shared {
            return tr("仅统计", "Inventory only").into();
        }
        super::format_cache_estimate(self.size_bytes, self.disk_bytes())
    }

    pub fn in_inventory(&self) -> bool {
        self.is_cleanable() || (self.category == CacheCategory::Shared && self.size_bytes > 0)
    }

    pub fn is_cleanable(&self) -> bool {
        self.category == CacheCategory::Development
            && self.size_bytes > 0
            && (self.cleanable_bytes > 0 || Self::prune_only(&self.clean_hint))
            && self.clean_cmd.as_ref().is_some_and(|cmd| !cmd.is_empty())
    }

    /// Eligible bytes for a cleanup estimate. Use size_bytes for occupancy.
    pub fn disk_bytes(&self) -> u64 {
        if self.is_cleanable() {
            self.cleanable_bytes.min(self.size_bytes)
        } else {
            0
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeCategory {
    Python,
    Node,
    Rust,
    Go,
    Java,
    Container,
    Ruby,
    Tool,
}

impl RuntimeCategory {
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Python => "python",
            Self::Node => "node",
            Self::Rust => "rust",
            Self::Go => "go",
            Self::Java => "java",
            Self::Container => "docker",
            Self::Ruby => "ruby",
            Self::Tool => "tool",
        }
    }
}

/// 本机正式基础环境 / 工具链（受保护，只读盘点，永远不进入清理计划）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemRuntime {
    pub id: String,
    pub category: RuntimeCategory,
    pub name: String,
    pub manager: String,
    pub version: String,
    pub path: PathBuf,
    pub dev_id: u64,
    pub size_bytes: u64,
    pub used_by_envs: Vec<String>,
    pub note: String,
}
