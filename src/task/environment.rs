//! Only child processes receive these changes. Never source a project's activation script.
use super::{PythonMode, RunArgs};
use crate::i18n::tr;
use crate::platform::normalize_for_match;
use crate::scanner::env_advise::discover_sibling_worktrees;
use serde::Serialize;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Default, Serialize)]
pub(super) struct Selection {
    pub python_env: Option<PathBuf>,
    pub cargo_target: Option<PathBuf>,
}

fn bin(env: &Path) -> PathBuf {
    env.join(if cfg!(windows) { "Scripts" } else { "bin" })
}

fn interpreter(env: &Path) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["python.exe"]
    } else {
        &["python", "python3"]
    };
    names
        .iter()
        .map(|name| bin(env).join(name))
        .find(|p| p.is_file())
}

pub(super) fn project_python(workspace: &Path) -> Option<PathBuf> {
    for name in [".venv", "venv"] {
        let path = workspace.join(name);
        if !path.exists() {
            continue;
        }
        // A broken preferred environment is not permission to switch to another one.
        if path.is_symlink() || interpreter(&path).is_none() {
            return None;
        }
        let cfg = fs::read_to_string(path.join("pyvenv.cfg")).ok()?;
        let pin = workspace.join(".python-version");
        if pin.exists() {
            let expected = fs::read_to_string(pin).ok()?;
            let version = cfg
                .lines()
                .filter_map(|line| line.split_once('='))
                .find(|(k, _)| matches!(k.trim(), "version" | "version_info"))?
                .1
                .trim();
            if version != expected.trim()
                && !version
                    .strip_prefix(expected.trim())
                    .is_some_and(|s| s.starts_with('.'))
            {
                return None;
            }
        }
        return Some(path);
    }
    None
}

fn same_inputs(a: &Path, b: &Path, files: &[&str], required: &[&str]) -> bool {
    let mut has_input = false;
    for name in files {
        let (left, right) = (a.join(name), b.join(name));
        if matches!(
            (left.try_exists(), right.try_exists()),
            (Ok(false), Ok(false))
        ) {
            continue;
        }
        let read = |p: &Path| {
            let meta = fs::symlink_metadata(p).ok()?;
            (meta.is_file() && meta.len() <= 8 * 1024 * 1024)
                .then(|| fs::read(p).ok())
                .flatten()
        };
        let (Some(x), Some(y)) = (read(&left), read(&right)) else {
            return false;
        };
        if x != y {
            return false;
        }
        has_input |= required.contains(name) && !x.is_empty();
    }
    has_input
}

fn is_python(program: &OsStr) -> bool {
    matches!(
        program.to_str(),
        Some("python" | "python3" | "python.exe" | "python3.exe")
    )
}

impl Selection {
    pub fn resolve(args: &RunArgs, workspace: &Path) -> Result<Self, String> {
        let mut selected = Self::default();
        let python = is_python(&args.command[0]);
        if let Some(raw) = &args.reuse_from {
            let root = fs::canonicalize(raw).map_err(|e| e.to_string())?;
            let siblings = discover_sibling_worktrees(workspace).2;
            if !siblings
                .iter()
                .any(|s| normalize_for_match(s) == normalize_for_match(&root))
            {
                return Err(tr(
                    "只能复用同一仓库的其他工作树",
                    "Expected a sibling Git worktree",
                )
                .into());
            }
            if python && args.python == PythonMode::Auto {
                let files = [
                    "pyproject.toml",
                    "uv.lock",
                    "poetry.lock",
                    "requirements.txt",
                    "Pipfile.lock",
                    ".python-version",
                ];
                if same_inputs(workspace, &root, &files, &files[1..5]) {
                    selected.python_env = project_python(&root);
                }
            } else if matches!(args.command[0].to_str(), Some("cargo" | "cargo.exe"))
                && same_inputs(
                    workspace,
                    &root,
                    &[
                        "Cargo.toml",
                        "Cargo.lock",
                        "rust-toolchain",
                        "rust-toolchain.toml",
                        ".cargo/config",
                        ".cargo/config.toml",
                    ],
                    &["Cargo.lock"],
                )
                && root.join("Cargo.toml").is_file()
            {
                let target = root.join("target");
                if target.is_dir() && !target.is_symlink() {
                    selected.cargo_target = Some(target);
                }
            }
            if selected.python_env.is_none() && selected.cargo_target.is_none() {
                return Err(tr(
                    "工作树依赖不匹配或没有可复用的环境，未运行任务",
                    "No compatible Python environment or Cargo target in the selected worktree",
                )
                .into());
            }
        } else if python
            && args.python == PythonMode::Auto
            && std::env::var_os("VIRTUAL_ENV").is_none()
            && std::env::var_os("CONDA_PREFIX").is_none()
        {
            selected.python_env = project_python(workspace);
        }
        Ok(selected)
    }

    pub fn prepare(&self, args: &RunArgs, root: &Path, limit: u64) -> Result<Command, String> {
        let common = |cmd: &mut Command| {
            for key in ["TMPDIR", "TEMP", "TMP"] {
                cmd.env(key, root.join("tmp"));
            }
            cmd.env("DEVREAPER_RESULTS_DIR", root.join("results"))
                .env(
                    "DEVREAPER_TASK_ID",
                    root.file_name().expect("private task root"),
                )
                .env("DEVREAPER_TMP_LIMIT_BYTES", limit.to_string());
        };
        let temporary = root.join(".venv");
        let env = if args.python == PythonMode::Temporary {
            let mut setup = Command::new(if cfg!(windows) { "python" } else { "python3" });
            common(&mut setup);
            let status = setup
                .args(["-m", "venv"])
                .arg(&temporary)
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err(tr(
                    "无法创建任务环境，已保留目录",
                    "Failed to create task environment. Files kept",
                )
                .into());
            }
            Some(&temporary)
        } else {
            self.python_env.as_ref()
        };
        let mut program = PathBuf::from(&args.command[0]);
        if let Some(env) = env
            && is_python(&args.command[0])
        {
            program = interpreter(env).ok_or("Python executable unavailable")?;
        }
        let mut cmd = Command::new(program);
        cmd.args(&args.command[1..]);
        common(&mut cmd);
        if let Some(env) = env {
            let old = std::env::var_os("PATH").unwrap_or_default();
            let paths = std::iter::once(bin(env)).chain(std::env::split_paths(&old));
            cmd.env(
                "PATH",
                std::env::join_paths(paths).map_err(|e| e.to_string())?,
            )
            .env("VIRTUAL_ENV", env)
            .env_remove("PYTHONHOME");
            if args.python == PythonMode::Temporary {
                cmd.env("UV_PROJECT_ENVIRONMENT", env);
            }
        }
        if let Some(target) = &self.cargo_target {
            cmd.env("CARGO_TARGET_DIR", target);
        }
        Ok(cmd)
    }
}
