//! These hosts load local modules rather than command-hook JSON. Keep the
//! modules self-contained and never execute them while detecting integration.
use super::*;

const BANNER: &str = "// Managed by DevReaper (session tracking)\n";
const EMIT: &str = include_str!("plugins/emit.js");
const PI_EMIT: &str = include_str!("plugins/pi-emit.js");
const COMMON: &str = include_str!("plugins/track.js");
const DSH_BEGIN: &str = "# BEGIN DevReaper tracking";
const DSH_END: &str = "# END DevReaper tracking";
const DSH_ID: &str = "devreaper-tracking";

enum Source {
    Module(&'static str),
    PiAsset(&'static str),
    Cordis(PathBuf),
}

struct Target {
    path: PathBuf,
    source: Source,
}

fn profiles(root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<_> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_type().is_ok_and(|t| t.is_dir())
                && !e.file_name().to_string_lossy().starts_with('.')
        })
        .map(|e| e.path())
        .collect();
    dirs.sort();
    dirs
}

fn targets(home: &Path, agent: &str, pi_app: bool) -> Vec<Target> {
    let module = |path, src| Target {
        path,
        source: Source::Module(src),
    };
    let mut files = Vec::new();
    match agent {
        "opencode" => files.push(module(
            opencode_dir(home).join("plugins/devreaper.js"),
            include_str!("plugins/opencode.js"),
        )),
        "pi" => {
            let desktop = has_pi_desktop(home, pi_app);
            let cli = home.join(".pi/agent");
            if !desktop || cli.is_dir() {
                files.push(module(
                    cli.join("extensions/devreaper.js"),
                    include_str!("plugins/pi.js"),
                ));
            }
            if desktop {
                let base = pi_dir(home);
                let roam = pi_roam(home, pi_app);
                let roots = if roam {
                    // The family plugin is loaded by all local Pi Roam profiles.
                    vec![base.clone()]
                } else {
                    let mut legacy = profiles(&base.join("pis"));
                    if legacy.is_empty() {
                        legacy.push(base.join("pis/default"));
                    }
                    legacy
                };
                for pi in roots {
                    let dir = pi.join("plugins/devreaper");
                    let asset = |path: &str, content| Target {
                        path: dir.join(path),
                        source: Source::PiAsset(content),
                    };
                    if roam {
                        files.extend([
                            asset("package.json", include_str!("plugins/pi-package.json")),
                            asset("tsconfig.json", include_str!("plugins/pi-tsconfig.json")),
                            asset("README.md", include_str!("plugins/pi-readme.md")),
                        ]);
                    }
                    files.push(asset("plugin.ts", include_str!("plugins/pi-plugin.ts")));
                    files.push(module(
                        dir.join("worker.ts"),
                        include_str!("plugins/pi-desktop.js"),
                    ));
                    // Publish the manifest last and remove it first.
                    if roam {
                        files.push(asset("plugin.json", include_str!("plugins/pi-plugin.json")));
                    }
                }
            }
        }
        "dsh" => {
            let root = dsh_dir(home);
            let script = root.join("devreaper/tracking.mjs");
            files.push(module(script.clone(), include_str!("plugins/dsh.js")));
            for profile in profiles(&root.join("profiles")) {
                let path = profile.join("cordis.patch.yml");
                if path.is_file() || profile.join("cordis.yml").is_file() {
                    files.push(Target {
                        path,
                        source: Source::Cordis(script.clone()),
                    });
                }
            }
        }
        _ => unreachable!(),
    }
    files
}

// Cordis composes a top-level list of patches. Edit only our exact block:
// other entries can contain credentials, YAML tags, anchors and comments.
fn patch(source: &str, path: &Path, uninstall: bool) -> Result<String, String> {
    let newline = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let path = json!(path.to_string_lossy());
    let entry = format!("- insert:\n    - id: {DSH_ID}\n      name: {path}\n{DSH_END}\n")
        .replace('\n', newline);
    let conflict = || {
        msg(
            "DSH 配置有冲突，已保留原文件",
            "Conflicting DSH patch, original file preserved",
        )
    };
    if let Some(start) = source.find(DSH_BEGIN) {
        let (prefix, rest) = source.split_at(start);
        if !prefix.is_empty() && !prefix.ends_with('\n') {
            return Err(conflict());
        }
        let (header, rest) = rest.split_once(newline).ok_or_else(conflict)?;
        let suffix = rest.strip_prefix(&entry).ok_or_else(conflict)?;
        if prefix.contains(DSH_ID) || suffix.contains(DSH_ID) || suffix.contains(DSH_BEGIN) {
            return Err(conflict());
        }
        if !uninstall {
            return Ok(source.into());
        }
        let original = match header.strip_prefix(DSH_BEGIN) {
            Some("") => prefix.to_owned(),
            Some(" (empty list)") if suffix.trim().is_empty() => format!("{prefix}[]{newline}"),
            Some(" (empty list)" | " (no newline)") if !suffix.is_empty() => prefix.to_owned(),
            Some(" (no newline)") => prefix.strip_suffix(newline).ok_or_else(conflict)?.into(),
            _ => return Err(conflict()),
        };
        return Ok(original + suffix);
    }
    if source.contains(DSH_ID) || source.contains(DSH_END) || source.contains(&path.to_string()) {
        return Err(conflict());
    }
    if uninstall {
        return Ok(source.into());
    }
    let mut base = source.to_owned();
    let mut flag = "";
    let mut lines = source
        .lines()
        .filter(|s| !s.trim().is_empty() && !s.trim_start().starts_with('#') && *s != "---");
    if let Some(first) = lines.next() {
        if first == "[]" && lines.next().is_none() && source.trim_end().ends_with("[]") {
            base.truncate(source.trim_end().len() - 2);
            flag = " (empty list)";
        } else if !(first.starts_with("- ") || first == "-")
            || source.lines().any(|s| s.trim() == "...")
        {
            return Err(conflict());
        }
    }
    if !base.is_empty() && !base.ends_with('\n') {
        base.push_str(newline);
        flag = " (no newline)";
    }
    Ok(format!("{base}{DSH_BEGIN}{flag}{newline}{entry}"))
}

impl Target {
    // None = no change, Some(empty) = remove a managed module.
    fn plan(&self, agent: &str, binary: &str, uninstall: bool) -> Result<Option<String>, String> {
        if self.path.is_symlink() {
            return Err(msg("保留链接，未修改", "Refusing to replace a symlink"));
        }
        let current = match fs::read_to_string(&self.path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        let old = current.as_deref().unwrap_or("");
        let next = match &self.source {
            Source::Module(body) => {
                if current.is_some() && !old.starts_with(BANNER) {
                    return Err(msg(
                        "已有同名插件，已保留",
                        "Existing third-party plugin preserved",
                    ));
                }
                if uninstall {
                    String::new()
                } else {
                    let emit = if agent == "pi" { PI_EMIT } else { EMIT };
                    format!(
                        "{BANNER}const binary = {};\nconst format = {};\n{emit}\n{COMMON}\n{body}",
                        json!(binary),
                        json!(agent)
                    )
                }
            }
            Source::PiAsset(content) => {
                // Plain JSON cannot carry the module banner. Only manage exact
                // copies of our own files, including during uninstall.
                if current.is_some() && old != *content {
                    return Err(msg("已有同名文件，已保留", "Existing Pi file preserved"));
                }
                if uninstall { String::new() } else { (*content).into() }
            }
            Source::Cordis(path) => patch(old, path, uninstall)?,
        };
        Ok((next != old).then_some(next))
    }

    fn report(&self, agent: &str, status: &str, detail: String) -> SetupChangeItem {
        SetupChangeItem {
            agent: agent.into(),
            component: "hooks".into(),
            path: self.path.display().to_string(),
            short_path: shorten_home(&self.path),
            status: status.into(),
            detail,
        }
    }
}

pub(crate) fn configured(home: &Path, agent: &str, binary: &str, pi_app: bool) -> bool {
    let files = targets(home, agent, pi_app);
    (agent != "dsh" || files.len() > 1)
        && files
            .iter()
            .all(|f| matches!(f.plan(agent, binary, false), Ok(None)))
}

pub(crate) fn setup(
    home: &Path,
    agent: &str,
    binary: &str,
    dry_run: bool,
    uninstall: bool,
) -> Vec<SetupChangeItem> {
    apply_targets(targets(home, agent, has_pi_app()), agent, binary, dry_run, uninstall)
}

fn apply_targets(
    mut files: Vec<Target>,
    agent: &str,
    binary: &str,
    dry_run: bool,
    uninstall: bool,
) -> Vec<SetupChangeItem> {
    if agent == "dsh" && files.len() == 1 && !uninstall {
        return vec![files[0].report(
            agent,
            "error",
            msg(
                "请先启动一次 DeepSeek Harness 创建配置",
                "Launch DeepSeek Harness once to create a profile",
            ),
        )];
    }
    // Check every path before writing. Remove profile entries before the module
    // so a failed uninstall cannot leave a dangling registration.
    if uninstall {
        files.reverse();
    }
    let mut plan = Vec::new();
    for file in files {
        match file.plan(agent, binary, uninstall) {
            Ok(next) => plan.push((file, next)),
            Err(e) => return vec![file.report(agent, "error", e)],
        }
    }
    let mut changes = Vec::new();
    for (file, next) in plan {
        let (status, detail) = if let Some(next) = next {
            if !dry_run {
                let result = if uninstall && !matches!(file.source, Source::Cordis(_)) {
                    fs::remove_file(&file.path).map_err(|e| e.to_string())
                } else {
                    write_file_atomic(&file.path, &next, true)
                };
                if let Err(e) = result {
                    changes.push(file.report(agent, "error", e));
                    break;
                }
            }
            match (dry_run, uninstall) {
                (true, true) => (
                    "would_remove",
                    msg("将移除自动追踪", "Would remove tracking"),
                ),
                (true, false) => (
                    "would_update",
                    msg("将接入自动追踪", "Would set up tracking"),
                ),
                (false, true) => ("removed", msg("已移除自动追踪", "Tracking removed")),
                (false, false) => (
                    "updated",
                    msg(
                        "已配置，请重载客户端后开启新会话验证",
                        "Reload the client and verify in a new session",
                    ),
                ),
            }
        } else {
            ("unchanged", msg("无需更改", "No change needed"))
        };
        changes.push(file.report(agent, status, detail));
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_setup_is_reversible_and_checks_every_profile_and_binary() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        for dir in [".config/pi/pis/default", ".config/pi/pis/work", ".pi/agent"] {
            fs::create_dir_all(home.join(dir)).unwrap();
        }
        let original = "# custom\n- id: other\n  config:\n    value: !!js ctx.example";
        let patch = home.join(".dsh/profiles/headless/cordis.patch.yml");
        fs::create_dir_all(patch.parent().unwrap()).unwrap();
        fs::write(&patch, original).unwrap();
        for (id, count) in [("pi", 5), ("dsh", 2), ("opencode", 1)] {
            let binary = "/test/has space/\"quoted\"/devreaper";
            let run = |dry, remove| apply_targets(targets(home, id, false), id, binary, dry, remove);
            let check = |bin| configured(home, id, bin, false);
            let preview = run(true, false);
            assert_eq!(preview.len(), count);
            assert!(preview.iter().all(|c| c.status == "would_update"));
            assert!(!check(binary));
            assert!(run(false, false).iter().all(|c| c.status == "updated"));
            assert!(check(binary));
            assert!(!check("/stale/bin"));
            assert!(run(false, false).iter().all(|c| c.status == "unchanged"));
            assert!(run(true, true).iter().all(|c| c.status == "would_remove"));
            assert!(check(binary));
            assert!(run(false, true).iter().all(|c| c.status == "removed"));
            assert!(!check(binary));
            assert!(run(false, true).iter().all(|c| c.status == "unchanged"));
        }
        assert_eq!(fs::read_to_string(&patch).unwrap(), original);
        assert_eq!(
            fs::read_to_string(patch.with_extension("yml.devreaper.bak")).unwrap(),
            original
        );
    }

    #[test]
    fn cordis_conflicts_and_foreign_plugins_are_preserved() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let path = home.join(".config/opencode/plugins/devreaper.js");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "custom").unwrap();
        for remove in [false, true] {
            assert_eq!(
                setup(home, "opencode", "bin", false, remove)[0].status,
                "error"
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), "custom");
        }
        for (profile, contents) in [
            ("a", "[]\n"),
            ("b", "- id: devreaper-tracking\n  name: other\n"),
        ] {
            let dir = home.join(".dsh/profiles").join(profile);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("cordis.patch.yml"), contents).unwrap();
        }
        assert_eq!(setup(home, "dsh", "bin", false, false)[0].status, "error");
        assert!(!home.join(".dsh/devreaper/tracking.mjs").exists());
        assert_eq!(
            fs::read_to_string(home.join(".dsh/profiles/a/cordis.patch.yml")).unwrap(),
            "[]\n"
        );
    }

    #[test]
    fn cordis_patch_preserves_comments_and_unrelated_additions() {
        let path = Path::new("/space here/dsh.mjs");
        for original in [
            "# header\r\n[]\r\n",
            "# profile\n- id: other\n",
            "- id: test",
        ] {
            let next = patch(original, path, false).unwrap();
            assert_eq!(patch(&next, path, false).unwrap(), next);
            assert_eq!(patch(&next, path, true).unwrap(), original);
            let updated = next + "- id: later\n";
            let restored = patch(&updated, path, true).unwrap();
            assert!(restored.ends_with("- id: later\n"));
            assert!(!restored.contains("[]") && !restored.contains("test- id:"));
        }
        assert!(patch("other: 1", path, false).is_err());
    }
}
