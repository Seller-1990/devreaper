use crate::config::{expand_tilde, home_dir};
use crate::domain::EnvKind;
use crate::scanner::outputs;
use crate::session::ledger::{classify_env_path, normalize_path_lexical};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedEnvRef {
    pub path: PathBuf,
    pub kind: EnvKind,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VenvCreationIntent {
    pub project_dir: PathBuf,
    pub target_path: Option<PathBuf>,
    pub target_label: String,
    pub tool: String,
}

#[derive(Debug, Default, Clone)]
pub struct ParsedCommand {
    /// 命令中涉及的工作目录（始终包含初始 cwd，遇到 `cd` 会追加目标目录）
    pub working_dirs: Vec<PathBuf>,
    /// 命令参数里显式出现的临时路径（原始路径，后续会折叠到顶层临时条目）
    pub temp_paths: Vec<PathBuf>,
    /// Keep the execution directory for each explicit temporary destination.
    pub temp_origins: Vec<(PathBuf, PathBuf)>,
    /// 命令显式或隐式使用到的环境路径
    pub used_envs: Vec<DetectedEnvRef>,
    /// 检测到的新建 Python 虚拟环境意图（供防重复建环境护栏使用）
    pub venv_creations: Vec<VenvCreationIntent>,
}

const READONLY_PREFIX_CMDS: &[&str] = &[
    "echo", "printf", "grep", "egrep", "fgrep", "rg", "git", "cat", "head", "tail", "less",
    "more", "ls", "ll", "find", "du", "df", "stat", "readlink", "which", "command", "type",
    "devreaper", "man", "help", "rm", "rmdir",
];

/// 解析一条 Shell 命令，提取工作目录变化、显式临时路径、环境引用与新建虚拟环境意图
pub fn parse_shell_command(cmd: &str, initial_cwd: &Path) -> ParsedCommand {
    let mut parsed = ParsedCommand::default();
    let mut cur_dir = initial_cwd.to_path_buf();
    parsed.working_dirs.push(cur_dir.clone());

    for segment in split_shell_segments(cmd) {
        let raw_tokens = tokenize_shell_segment(&segment);
        if raw_tokens.is_empty() {
            continue;
        }
        if raw_tokens[0].starts_with('#') {
            continue;
        }

        // 剥离前置环境变量赋值（如 VIRTUAL_ENV=/path/to/.venv python foo.py）
        let mut idx = 0usize;
        while idx < raw_tokens.len() && is_env_assignment(&raw_tokens[idx]) {
            if let Some((k, v)) = raw_tokens[idx].split_once('=') {
                if k == "VIRTUAL_ENV" && !v.is_empty() {
                    let p = resolve_user_path(v, &cur_dir);
                    let kind = classify_env_path(&p).unwrap_or(EnvKind::PythonVenv);
                    push_unique_env(&mut parsed.used_envs, p, kind);
                } else if matches!(k, "TMPDIR" | "TMP" | "TEMP") && !v.is_empty() {
                    let path = resolve_user_path(v, &cur_dir);
                    parsed.temp_origins.push((path.clone(), cur_dir.clone()));
                    push_unique_path(&mut parsed.temp_paths, path);
                }
            }
            idx += 1;
        }
        if idx >= raw_tokens.len() {
            continue;
        }

        let tokens = &raw_tokens[idx..];
        let head_base = command_basename(&tokens[0]);

        // 1. 追踪 `cd <dir>` 以正确解析后续相对路径
        if head_base == "cd" {
            if let Some(arg) = tokens.get(1) {
                if arg == "-" {
                    continue;
                }
                cur_dir = resolve_user_path(arg, &cur_dir);
                push_unique_path(&mut parsed.working_dirs, cur_dir.clone());
            } else {
                cur_dir = home_dir();
                push_unique_path(&mut parsed.working_dirs, cur_dir.clone());
            }
            continue;
        }

        // 跳过纯只读/打印/搜索命令与 devreaper 自身，避免误报
        if READONLY_PREFIX_CMDS.contains(&head_base)
            && !tokens.iter().any(|t| t.starts_with('>') || t.starts_with("2>") || t.starts_with("1>"))
        {
            continue;
        }

        // 2. 从所有 token 提取显式临时路径
        for tok in tokens {
            if let Some(tmp_path) = extract_temp_path_from_token(tok) {
                parsed.temp_origins.push((tmp_path.clone(), cur_dir.clone()));
                push_unique_path(&mut parsed.temp_paths, tmp_path);
            }
        }

        // Explicit destinations also cover scripts writing inside a build tree.
        for token in &tokens[1..] {
            let value = strip_flag_prefix(token.trim_start_matches('>'));
            if value.starts_with('-') || value.is_empty() { continue; }
            let dest = resolve_user_path(value, &cur_dir);
            for parent in dest.ancestors() {
                let Some(name) = parent.file_name().and_then(|s| s.to_str()) else { continue; };
                let Some(root) = parent.parent() else { continue; };
                if root.ends_with("node_modules") && matches!(name, ".vite" | ".vite-temp") {
                    continue; // The same bytes are already tracked under node_modules.
                }
                let kind = match name {
                    _ if outputs::is_build_output_name(parent) => {
                        let Some(output) = outputs::describe(parent) else {continue;};
                        output.kind
                    }
                    "node_modules" if root.join("package.json").is_file() => EnvKind::NodeModules,
                    ".venv" | "venv" if root.join("pyproject.toml").is_file() => EnvKind::PythonVenv,
                    _ => continue,
                };
                push_unique_env(&mut parsed.used_envs, parent.to_owned(), kind);
                break;
            }
        }

        // 3. 识别显式调用的虚拟环境路径（如 `.venv/bin/python`、`source venv/bin/activate`）
        detect_explicit_env_tokens(tokens, &cur_dir, &mut parsed.used_envs);

        // 4. 识别工具级隐式环境使用 & 新建虚拟环境意图
        detect_tool_env_and_creation(
            head_base,
            tokens,
            &cur_dir,
            &mut parsed.used_envs,
            &mut parsed.venv_creations,
        );
    }

    parsed
}

fn detect_explicit_env_tokens(
    tokens: &[String],
    cur_dir: &Path,
    used_envs: &mut Vec<DetectedEnvRef>,
) {
    // `source <env>/bin/activate` 或 `. <env>/bin/activate`
    if (tokens[0] == "source" || tokens[0] == ".")
        && let Some(target) = tokens.get(1)
        && let Some(env_dir) = strip_bin_suffix(target)
    {
        let resolved = resolve_user_path(env_dir, cur_dir);
        let kind = classify_env_path(&resolved).unwrap_or(EnvKind::PythonVenv);
        push_unique_env(used_envs, resolved, kind);
    }

    for tok in tokens {
        let cleaned = strip_flag_prefix(tok);
        if let Some(env_dir) = strip_bin_suffix(cleaned) {
            let base = Path::new(env_dir)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            let looks_like_venv = base == ".venv"
                || base == "venv"
                || base.contains("venv")
                || env_dir.contains("/envs/")
                || env_dir.contains("/virtualenvs/");
            if looks_like_venv {
                let resolved = resolve_user_path(env_dir, cur_dir);
                let kind = classify_env_path(&resolved).unwrap_or_else(|| {
                    if env_dir.contains("/envs/") {
                        EnvKind::Conda
                    } else {
                        EnvKind::PythonVenv
                    }
                });
                push_unique_env(used_envs, resolved, kind);
            }
        }
    }
}

fn detect_tool_env_and_creation(
    head_base: &str,
    tokens: &[String],
    cur_dir: &Path,
    used_envs: &mut Vec<DetectedEnvRef>,
    creations: &mut Vec<VenvCreationIntent>,
) {
    // Track only known destinations. A project manifest alone cannot tell
    // us that a command used every output in that project.
    let mut record = |root: &Path, names: &[&str]| {
        for name in names {
            let path = root.join(name);
            if let Some(out) = outputs::describe(&path) {
                push_unique_env(used_envs, path, out.kind);
            }
        }
    };
    let has = |word: &str| tokens.iter().any(|t| t == word);
    match head_base {
        "dotnet" if has("build") || has("run") || has("test") || has("publish") => {
            record(cur_dir, &["obj", "bin"])
        }
        "swift" if has("build") || has("test") || has("run") => record(cur_dir, &[".build"]),
        "flutter" | "dart" if has("build") || has("run") || has("test") || has("pub") => {
            record(cur_dir, &[".dart_tool"]);
            if has("build") || has("run") || has("test") {
                record(cur_dir, &["build"]);
            }
        }
        "cmake" => {
            if let Some(dest) = option_value(&tokens[1..], &["--build", "-B"]) {
                let path = resolve_user_path(dest, cur_dir);
                if outputs::is_build_output_name(&path)
                    && path
                        .parent()
                        .is_some_and(|d| d.join("CMakeLists.txt").is_file())
                {
                    push_unique_env(used_envs, path, EnvKind::CmakeBuild);
                }
            }
        }
        "pytest" | "py.test" => record(cur_dir, &[".pytest_cache"]),
        "mypy" => record(cur_dir, &[".mypy_cache"]),
        "ruff" => record(cur_dir, &[".ruff_cache"]),
        "python" | "python3" | "uv" if has("pytest") => record(cur_dir, &[".pytest_cache"]),
        _ => {}
    }
    // Python `-m venv <dest>`
    if (head_base == "python"
        || head_base == "python3"
        || (head_base.starts_with("python3.") && head_base.len() <= 12))
        && let Some(m_pos) = tokens.iter().position(|t| t == "-m")
        && tokens.get(m_pos + 1).map(String::as_str) == Some("venv")
        && let Some(dest) = first_positional_after(&tokens[m_pos + 2..], &["--prompt"])
    {
        let target = resolve_user_path(dest, cur_dir);
        creations.push(VenvCreationIntent {
            project_dir: cur_dir.to_path_buf(),
            target_path: Some(target),
            target_label: dest.to_string(),
            tool: format!("{head_base} -m venv"),
        });
        return;
    }

    // `virtualenv <dest>`
    if head_base == "virtualenv"
        && let Some(dest) = first_positional_after(&tokens[1..], &["-p", "--python", "--prompt"])
    {
        let target = resolve_user_path(dest, cur_dir);
        creations.push(VenvCreationIntent {
            project_dir: cur_dir.to_path_buf(),
            target_path: Some(target),
            target_label: dest.to_string(),
            tool: "virtualenv".to_string(),
        });
        return;
    }

    // `uv venv [dest]` / `uv run` / `uv pip` / `uv sync`
    if head_base == "uv"
        && let Some(sub) = tokens.get(1).map(String::as_str)
    {
        match sub {
            "venv" => {
                let dest = first_positional_after(
                    &tokens[2..],
                    &["-p", "--python", "--prompt", "--index-url", "--cache-dir"],
                )
                .unwrap_or(".venv");
                let target = resolve_user_path(dest, cur_dir);
                creations.push(VenvCreationIntent {
                    project_dir: cur_dir.to_path_buf(),
                    target_path: Some(target),
                    target_label: dest.to_string(),
                    tool: "uv venv".to_string(),
                });
            }
            "run" | "pip" | "sync" => {
                let default_venv = cur_dir.join(".venv");
                push_unique_env(used_envs, default_venv, EnvKind::UvEnv);
            }
            _ => {}
        }
        return;
    }

    // `conda` / `mamba` / `micromamba`
    if matches!(head_base, "conda" | "mamba" | "micromamba")
        && let Some(sub) = tokens.get(1).map(String::as_str)
    {
        match sub {
            "create" => {
                let target_p = option_value(&tokens[2..], &["-p", "--prefix"]);
                let target_n = option_value(&tokens[2..], &["-n", "--name"]);
                let (target_path, target_label) = if let Some(p) = target_p {
                    (Some(resolve_user_path(p, cur_dir)), p.to_string())
                } else if let Some(n) = target_n {
                    (resolve_conda_named_env(n), format!("conda:{n}"))
                } else {
                    (None, "conda".to_string())
                };
                creations.push(VenvCreationIntent {
                    project_dir: cur_dir.to_path_buf(),
                    target_path,
                    target_label,
                    tool: format!("{head_base} create"),
                });
            }
            "run" | "activate" => {
                if let Some(p) = option_value(&tokens[2..], &["-p", "--prefix"]) {
                    push_unique_env(used_envs, resolve_user_path(p, cur_dir), EnvKind::Conda);
                } else if let Some(n) = option_value(&tokens[2..], &["-n", "--name"]) {
                    if let Some(resolved) = resolve_conda_named_env(n) {
                        push_unique_env(used_envs, resolved, EnvKind::Conda);
                    }
                } else if sub == "activate"
                    && let Some(arg) = tokens.get(2)
                    && !arg.starts_with('-')
                {
                    if arg.contains('/') {
                        push_unique_env(used_envs, resolve_user_path(arg, cur_dir), EnvKind::Conda);
                    } else if let Some(resolved) = resolve_conda_named_env(arg) {
                        push_unique_env(used_envs, resolved, EnvKind::Conda);
                    }
                }
            }
            _ => {}
        }
        return;
    }

    // Keep destinations even if absent before the command. The post-hook
    // checks existence and manifests before registering an environment.
    if matches!(
        head_base,
        "npm" | "pnpm" | "yarn" | "bun" | "npx" | "next" | "nuxt" | "vite"
    ) {
        let root = option_value(&tokens[1..], &["--prefix", "--cwd", "--dir", "-C"])
            .map(|p| resolve_user_path(p, cur_dir))
            .unwrap_or_else(|| cur_dir.to_owned());
        if tokens.iter().any(|t| {
            matches!(
                t.as_str(),
                "install" | "i" | "add" | "ci" | "run" | "test" | "build" | "dev" | "update"
            )
        }) {
            push_unique_env(used_envs, root.join("node_modules"), EnvKind::NodeModules);
            if root.join("package.json").is_file()
                && tokens
                    .iter()
                    .any(|t| matches!(t.as_str(), "dev" | "build" | "generate"))
            {
                for name in [".next", ".nuxt", ".svelte-kit", ".vite", "dist"] {
                    if name == "dist" && !tokens.iter().any(|t| t == "build") {
                        continue;
                    }
                    let path = root.join(name);
                    if let Some(output) = outputs::describe(&path) {
                        push_unique_env(used_envs, path, output.kind);
                    }
                }
            }
        }
    }
    if head_base == "cargo"
        && tokens.iter().any(|t| {
            matches!(
                t.as_str(),
                "build" | "test" | "run" | "check" | "clippy" | "bench" | "doc" | "b" | "t" | "r"
            )
        })
    {
        let root = option_value(&tokens[1..], &["--manifest-path"])
            .map(|p| resolve_user_path(p, cur_dir))
            .and_then(|p| p.parent().map(Path::to_owned))
            .unwrap_or_else(|| cur_dir.to_owned());
        if let Some(project) = root.ancestors().find(|p| p.join("Cargo.toml").is_file()) {
            push_unique_env(used_envs, project.join("target"), EnvKind::RustTarget);
        }
    }
    if matches!(head_base, "mvn" | "mvnw" | "gradle" | "gradlew") {
        let name = if head_base.starts_with("mvn") {
            "target"
        } else {
            "build"
        };
        push_unique_env(used_envs, cur_dir.join(name), EnvKind::JavaBuild);
    }
}

fn strip_bin_suffix(token: &str) -> Option<&str> {
    if let Some(idx) = token.find("/bin/") {
        let prefix = &token[..idx];
        if !prefix.is_empty() {
            return Some(prefix);
        }
    }
    None
}

fn strip_flag_prefix(token: &str) -> &str {
    if let Some((left, right)) = token.split_once('=')
        && (left.starts_with('-') || is_env_assignment(token))
    {
        return right;
    }
    token
}

fn extract_temp_path_from_token(raw: &str) -> Option<PathBuf> {
    // 剥离重定向符号 `>`, `>>`, `2>`, `1>`, `<` 与 `--flag=value`
    let mut s = raw.trim();
    for prefix in ["2>>", "1>>", ">>", "2>", "1>", "&>", ">", "<"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest;
            break;
        }
    }
    if let Some((left, right)) = s.split_once('=')
        && (left.starts_with('-') || left == "of")
    {
        s = right;
    }
    s = s.trim_matches(|c| c == '"' || c == '\'');
    if s.is_empty() {
        return None;
    }

    if s.starts_with("/tmp/") || s.starts_with("/private/tmp/") {
        return Some(PathBuf::from(s));
    }

    for var in ["TMPDIR", "TEMP", "TMP"] {
        let Ok(tmpdir) = std::env::var(var) else {
            continue;
        };
        let clean_tmpdir = tmpdir.trim_end_matches(['/', '\\']);
        if clean_tmpdir.is_empty() {
            continue;
        }
        let env_prefixes = [
            format!("${var}/"),
            format!("${{{var}}}/"),
            format!("${var}\\"),
            format!("${{{var}}}\\"),
            format!("%{var}%\\"),
            format!("%{var}%/"),
        ];
        for prefix in &env_prefixes {
            if let Some(rest) = s.strip_prefix(prefix.as_str()) {
                return Some(PathBuf::from(clean_tmpdir).join(rest));
            }
        }
        let cand = crate::platform::normalize_for_match(Path::new(s));
        let root = crate::platform::normalize_for_match(Path::new(clean_tmpdir));
        if cand != root && crate::platform::path_is_inside(&cand, &root) {
            return Some(cand);
        }
    }

    None
}

fn resolve_conda_named_env(name: &str) -> Option<PathBuf> {
    let home = home_dir();
    let mut roots = vec![
        home.join("miniconda3/envs"),
        home.join("anaconda3/envs"),
        home.join("miniforge3/envs"),
        home.join("mambaforge/envs"),
        home.join("opt/anaconda3/envs"),
        home.join(".conda/envs"),
        PathBuf::from("/opt/conda/envs"),
    ];
    if let Some(exe) = std::env::var_os("CONDA_EXE").map(PathBuf::from)
        && let Some(base) = exe.parent().and_then(Path::parent)
    {
        roots.push(base.join("envs"));
    }
    for root in &roots {
        let p = root.join(name);
        if p.is_dir() {
            return Some(p);
        }
    }
    roots.first().map(|r| r.join(name))
}

fn resolve_user_path(raw: &str, cur_dir: &Path) -> PathBuf {
    let expanded = expand_tilde(raw);
    if expanded.is_absolute() {
        normalize_path_lexical(&expanded)
    } else {
        normalize_path_lexical(&cur_dir.join(expanded))
    }
}

fn first_positional_after<'a>(args: &'a [String], value_flags: &[&str]) -> Option<&'a str> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            return args.get(i + 1).map(String::as_str);
        }
        if value_flags.contains(&a) {
            i += 2;
            continue;
        }
        if a.starts_with('-') {
            i += 1;
            continue;
        }
        return Some(a);
    }
    None
}

fn option_value<'a>(args: &'a [String], names: &[&str]) -> Option<&'a str> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if names.contains(&a) {
            return args.get(i + 1).map(String::as_str);
        }
        for name in names {
            if let Some(rest) = a.strip_prefix(name)
                && let Some(val) = rest.strip_prefix('=')
            {
                return Some(val);
            }
        }
        i += 1;
    }
    None
}

fn command_basename(token: &str) -> &str {
    token.rsplit('/').next().unwrap_or(token)
}

fn is_env_assignment(token: &str) -> bool {
    let Some((k, _)) = token.split_once('=') else {
        return false;
    };
    !k.is_empty()
        && k.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !k.starts_with(|c: char| c.is_ascii_digit())
}

fn push_unique_path(list: &mut Vec<PathBuf>, p: PathBuf) {
    if !list.contains(&p) {
        list.push(p);
    }
}

fn push_unique_env(list: &mut Vec<DetectedEnvRef>, path: PathBuf, kind: EnvKind) {
    if !list.iter().any(|e| e.path == path) {
        let label = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        list.push(DetectedEnvRef { path, kind, label });
    }
}

/// 按 Shell 控制分隔符（&&, ||, ;, |, \n）切分命令，保留引号内完整内容
fn split_shell_segments(input: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut cur = String::new();
    let mut chars = input.chars().peekable();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    while let Some(c) = chars.next() {
        if escaped {
            cur.push(c);
            escaped = false;
            continue;
        }
        if c == '\\' && !in_single {
            escaped = true;
            cur.push(c);
            continue;
        }
        if c == '\'' && !in_double {
            in_single = !in_single;
            cur.push(c);
            continue;
        }
        if c == '"' && !in_single {
            in_double = !in_double;
            cur.push(c);
            continue;
        }
        if !in_single && !in_double {
            if c == ';' || c == '\n' {
                let s = cur.trim();
                if !s.is_empty() {
                    segments.push(s.to_string());
                }
                cur.clear();
                continue;
            }
            if c == '&' && chars.peek() == Some(&'&') {
                chars.next();
                let s = cur.trim();
                if !s.is_empty() {
                    segments.push(s.to_string());
                }
                cur.clear();
                continue;
            }
            if c == '|' {
                if chars.peek() == Some(&'|') {
                    chars.next();
                }
                let s = cur.trim();
                if !s.is_empty() {
                    segments.push(s.to_string());
                }
                cur.clear();
                continue;
            }
        }
        cur.push(c);
    }
    let tail = cur.trim();
    if !tail.is_empty() {
        segments.push(tail.to_string());
    }
    segments
}

fn tokenize_shell_segment(seg: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    for c in seg.chars() {
        if escaped {
            cur.push(c);
            escaped = false;
            continue;
        }
        if c == '\\' && !in_single {
            escaped = true;
            continue;
        }
        if c == '\'' && !in_double {
            in_single = !in_single;
            continue;
        }
        if c == '"' && !in_single {
            in_double = !in_double;
            continue;
        }
        if !in_single && !in_double && c.is_whitespace() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            continue;
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cd_venv_creation_and_tmp_paths() {
        let parsed = parse_shell_command(
            "cd /work/demo && python3 -m venv .venv2 && .venv/bin/python run.py --out=/tmp/demo-run-01/out.csv > /tmp/demo-log.txt",
            Path::new("/work"),
        );
        assert_eq!(parsed.working_dirs.len(), 2);
        assert_eq!(parsed.working_dirs[1], PathBuf::from("/work/demo"));
        assert_eq!(parsed.venv_creations.len(), 1);
        assert_eq!(
            parsed.venv_creations[0].target_path,
            Some(PathBuf::from("/work/demo/.venv2"))
        );
        assert!(parsed.temp_paths.contains(&PathBuf::from("/tmp/demo-run-01/out.csv")));
        assert!(parsed.temp_paths.contains(&PathBuf::from("/tmp/demo-log.txt")));
        assert!(parsed.used_envs.iter().any(|e| e.path == *"/work/demo/.venv"));
    }

    #[test]
    fn skips_readonly_echo_and_grep_false_positives() {
        let parsed = parse_shell_command(
            "echo 'python -m venv .venv2 > /tmp/fake' && rg 'uv venv' src/",
            Path::new("/work"),
        );
        assert!(parsed.venv_creations.is_empty());
        assert!(parsed.temp_paths.is_empty());
    }

    #[test]
    fn detects_uv_and_conda_creation() {
        let uv_p = parse_shell_command("uv venv --python 3.12 .venv-alt", Path::new("/proj"));
        assert_eq!(uv_p.venv_creations.len(), 1);
        assert_eq!(
            uv_p.venv_creations[0].target_path,
            Some(PathBuf::from("/proj/.venv-alt"))
        );

        let conda_p = parse_shell_command("conda create -y -p /proj/conda-env python=3.11", Path::new("/proj"));
        assert_eq!(conda_p.venv_creations.len(), 1);
        assert_eq!(
            conda_p.venv_creations[0].target_path,
            Some(PathBuf::from("/proj/conda-env"))
        );
    }
}
