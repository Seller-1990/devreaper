//! Rebuildable outputs are independent of the project's activity age.
//! Use only private project fixtures. Never invoke an installed build tool.
use chrono::Utc;
use devreaper::analyzer::analyze_envs;
use devreaper::cleaner::{executor::execute_plan_with_audit, plan_from_envs};
use devreaper::config::Config;
use devreaper::domain::{AuditAction, CleanMode, EnvEntry, EnvStatus};
use devreaper::guard::history::ActivityLedger;
use devreaper::platform::open_files::OpenFileSnapshot;
use devreaper::platform::process::{ProcInfo, ProcessSnapshot, ScheduledTaskIndex};
use devreaper::scanner::env_detector::discover_all_envs;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

fn config(root: &Path) -> Config {
    let mut cfg = Config::default();
    cfg.scan.project_roots = vec![root.display().to_string()];
    cfg.scan.scan_home_wide = false;
    cfg.scan.include_build_artifacts = true;
    cfg.scan.include_node_modules = true;
    cfg
}

fn fixture(root: &Path, name: &str, manifest: &str, output: &str) -> PathBuf {
    let project = root.join(name);
    let path = project.join(output);
    fs::create_dir_all(&path).unwrap();
    fs::write(project.join(manifest), "fixture").unwrap();
    fs::write(path.join("file"), vec![1; 1024 * 1024 + 1]).unwrap();
    path
}

fn scan(cfg: &Config, procs: Vec<ProcInfo>) -> Vec<EnvEntry> {
    analyze_envs(
        discover_all_envs(cfg),
        cfg,
        &ProcessSnapshot { procs },
        &OpenFileSnapshot::default(),
        &ScheduledTaskIndex::default(),
        &ActivityLedger::default(),
        Utc::now(),
    )
}

fn proc_in(name: &str, cwd: &Path) -> ProcInfo {
    ProcInfo {
        pid: 111,
        name: name.into(),
        exe: None,
        cwd: Some(cwd.into()),
        cmd_joined: name.into(),
        rss_bytes: 0,
        paused: false,
    }
}

#[test]
fn idle_builds_are_eligible_even_after_recent_writes_but_dependencies_are_not() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    for (project, manifest, dir) in [
        ("rust", "Cargo.toml", "target"),
        ("maven", "pom.xml", "target"),
        ("gradle", "build.gradle.kts", "build"),
        ("next", "package.json", ".next"),
        ("nuxt", "package.json", ".nuxt"),
        ("svelte", "package.json", ".svelte-kit"),
        ("web", "package.json", "node_modules"),
        ("php", "composer.json", "vendor"),
        ("other", "go.mod", "build"),
    ] {
        fixture(root, project, manifest, dir);
    }
    let nested = fixture(root, "nested", "Cargo.toml", "target");
    fs::write(nested.join("Cargo.toml"), "project").unwrap();
    let envs = scan(&config(root), vec![proc_in("zsh", &root.join("rust"))]);
    assert_eq!(envs.len(), 8);
    assert_eq!(
        envs.iter()
            .filter(|e| e.status.is_cleanable_by_default())
            .count(),
        6
    );
    for e in envs {
        if e.kind.is_build_artifact() {
            assert_eq!(e.status, EnvStatus::Rebuildable);
            assert!(e.reconstruct.has_manifest);
            assert!(e.status.selected_by("orphan,stale,rebuildable"));
            assert!(!e.status.selected_by("orphan,stale"));
        } else {
            assert_eq!(e.status, EnvStatus::Active);
        }
    }
}

#[test]
fn project_processes_and_allowlist_override_an_idle_output_directory() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let mut cfg = config(root);
    let protected = fixture(root, "pinned", "Cargo.toml", "target");
    assert!(cfg.toggle_protected_env(&protected));
    let mut procs = vec![];
    for (project, manifest, dir, runner) in [
        ("rust", "Cargo.toml", "target", "cargo"),
        ("maven", "pom.xml", "target", "java"),
        ("gradle", "build.gradle", "build", "gradle"),
        ("next", "package.json", ".next", "node"),
    ] {
        fixture(root, project, manifest, dir);
        procs.push(proc_in(runner, &root.join(project)));
    }
    let held = fixture(root, "open", "Cargo.toml", "target");
    procs.push(proc_in("unrelated-reader", &held));
    fixture(root, "cli", "Cargo.toml", "target");
    let mut outside = proc_in("cargo", root);
    outside.cmd_joined = format!(
        "cargo build --manifest-path={}",
        root.join("cli/Cargo.toml").display()
    );
    procs.push(outside);
    let envs = scan(&cfg, procs);
    assert_eq!(envs.len(), 7);
    assert!(envs.iter().all(|e| !e.status.is_cleanable_by_default()));
    assert!(envs.iter().all(|e| e.path == protected || e.is_locked()));
    assert!(
        plan_from_envs(
            &envs.iter().collect::<Vec<_>>(),
            CleanMode::Quarantine,
            false,
            &cfg
        )
        .items
        .is_empty()
    );
}

#[test]
fn execution_rechecks_the_manifest_after_preview() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let cfg = config(root);
    let output = fixture(root, "rust", "Cargo.toml", "target");
    let envs = scan(&cfg, Vec::new());
    let plan = plan_from_envs(&[&envs[0]], CleanMode::Quarantine, false, &cfg);
    assert_eq!(plan.items.len(), 1);
    fs::rename(
        root.join("rust/Cargo.toml"),
        root.join("rust/Cargo.toml.bak"),
    )
    .unwrap();
    let result = execute_plan_with_audit(&plan, AuditAction::ManualClean, &cfg, 0, false);
    assert_eq!(result.skipped_runtime, 1);
    assert_eq!(result.succeeded, 0);
    assert!(output.join("file").is_file());
}

#[test]
fn cli_status_and_project_filters_intersect_without_expanding_existing_defaults() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    let root = home.join("Project");
    let requested = fixture(&root, "selected", "pom.xml", "target");
    let dependencies = fixture(&root, "selected", "package.json", "node_modules");
    let other = fixture(&root, "other", "Cargo.toml", "target");
    let cfg = home.join(".config/devreaper/config.toml");
    fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    fs::write(
        cfg,
        "[scan]\nproject_roots = [\"~/Project\"]\nscan_home_wide = false\n",
    )
    .unwrap();
    let preview = |args: &[&str]| {
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_devreaper"))
            .env("HOME", home)
            .env("USERPROFILE", home)
            .args(["clean", "--target", "envs", "--json"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice::<devreaper::domain::CleanPlan>(&result.stdout).unwrap()
    };
    assert!(preview(&[]).items.is_empty());
    assert!(preview(&["--status", "orphan,stale"]).items.is_empty());
    let items = preview(&["--only", "selected", "--status", "rebuildable"]).items;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].path, requested);
    assert!(requested.is_dir() && other.is_dir() && dependencies.is_dir());
}

fn populate(dir: &Path, file: &str, data: &str) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

#[test]
fn new_outputs_need_both_a_project_and_generated_content_and_become_locked_when_busy() {
    let home = TempDir::new().unwrap();
    let root = home.path();
    let cfg = config(root);
    let mut processes = Vec::new();
    let fixtures = [
        (
            "cmake",
            "CMakeLists.txt",
            "cmake-build-debug",
            "CMakeFiles/hello.dir/app.cpp.o",
            "cmake",
            "cmake",
        ),
        ("make", "Makefile", "obj", "hello.o", "make", "make"),
        (
            "dotnet",
            "App.csproj",
            "bin",
            "Debug/net8.0/App.dll",
            "dotnet",
            "dotnet",
        ),
        (
            "msbuild",
            "App.fsproj",
            "obj",
            "project.assets.json",
            "dotnet",
            "MSBuild",
        ),
        (
            "flutter",
            "pubspec.yaml",
            "build",
            "flutter_assets/AssetManifest.bin",
            "dart",
            "flutter",
        ),
        (
            "dart",
            "pubspec.yaml",
            ".dart_tool",
            "package_config.json",
            "dart",
            "dart",
        ),
        (
            "swift",
            "Package.swift",
            ".build",
            "debug.yaml",
            "swift",
            "swift-build",
        ),
        (
            "vite",
            "package.json",
            ".vite",
            "deps/_metadata.json",
            "vite",
            "vite",
        ),
        (
            "python",
            "pyproject.toml",
            "src/__pycache__",
            "main.cpython-312.pyc",
            "py-cache",
            "python3.12",
        ),
        (
            "pytest",
            "pytest.ini",
            ".pytest_cache",
            "v/cache/nodeids",
            "py-cache",
            "pytest",
        ),
        (
            "ruff",
            "ruff.toml",
            ".ruff_cache",
            "0.1/12345",
            "py-cache",
            "ruff",
        ),
        (
            "mypy",
            "mypy.ini",
            ".mypy_cache",
            "3.12/foo.data.json",
            "py-cache",
            "mypy",
        ),
    ];
    for (dir, manifest, output, artifact, _, runner) in fixtures {
        let repo = root.join(dir);
        populate(
            &repo,
            manifest,
            if dir == "vite" {
                r#"{"devDependencies":{"vite":"1"}}"#
            } else {
                "fixture"
            },
        );
        let path = repo.join(output);
        populate(&path, artifact, "built");
        match dir {
            "cmake" => populate(
                &path,
                "CMakeCache.txt",
                &format!("CMAKE_HOME_DIRECTORY:INTERNAL={}", repo.display()),
            ),
            "swift" => populate(&path, "build.db", "db"),
            "python" => populate(&repo, "src/main.py", "print(1)"),
            "pytest" | "ruff" | "mypy" => populate(
                &path,
                "CACHEDIR.TAG",
                "Signature: 8a477f597d28d172789f06886806bc55",
            ),
            _ => {}
        }
        processes.push(proc_in(runner, &repo));
    }
    let envs = scan(&cfg, vec![]);
    assert_eq!(envs.len(), fixtures.len(), "{envs:#?}");
    for (dir, _, child, _, kind, _) in fixtures {
        let e = envs
            .iter()
            .find(|e| e.path == root.join(dir).join(child))
            .unwrap();
        assert_eq!(e.kind.short_label(), kind);
        assert_eq!(e.status, EnvStatus::Rebuildable, "{e:#?}");
        assert!(e.reconstruct.has_manifest);
        assert!(!e.kind.is_python(), "caches must never trigger pip freeze");
    }
    let busy = scan(&cfg, processes);
    assert!(busy.iter().all(|e| e.is_locked()), "{busy:#?}");
    let mut off = cfg;
    off.scan.include_build_artifacts = false;
    assert!(scan(&off, vec![]).is_empty());
}

#[test]
fn collision_names_mixed_outputs_and_published_assets_never_enter_cleanup() {
    let home = TempDir::new().unwrap();
    let root = home.path();
    let cfg = config(root);
    for sub in [
        "bin",
        "obj",
        "out",
        "build",
        "dist",
        ".build",
        ".dart_tool",
        ".vite",
        "cmake-build-release",
    ] {
        populate(root, &format!("ordinary/{sub}/main.cpp"), "source");
    }
    populate(root, "ordinary/Makefile", "all:");
    populate(root, "ordinary/package.json", "{}");
    populate(root, "make/Makefile", "all:");
    populate(root, "make/build/main.o", "built");
    populate(root, "make/build/README.md", "notes");
    populate(root, "sharp/Project.csproj", "project");
    populate(root, "sharp/bin/Debug/program.dll", "built");
    populate(root, "sharp/bin/Debug/appsettings.json", "important");
    populate(root, "swift/Package.swift", "package");
    populate(root, "swift/.build/build.db", "db");
    populate(root, "swift/.build/debug.yaml", "debug");
    populate(
        root,
        "swift/.build/checkouts/library/code.swift",
        "local changes",
    );
    populate(root, "vue/package.json", r#"{"dependencies":{"vue":"3"}}"#);
    populate(root, "vue/dist/index.html", "published");
    populate(root, "python/pyproject.toml", "[project]");
    populate(root, "python/__pycache__/lost.pyc", "only copy");
    populate(root, "nested/pubspec.yaml", "name: app");
    populate(root, "nested/build/.git/HEAD", "repo");
    populate(
        root,
        "nested/build/flutter_assets/AssetManifest.bin",
        "built",
    );
    let result = scan(&cfg, vec![]);
    assert_eq!(result.len(), 5, "{result:#?}");
    for e in &result {
        assert_eq!(e.status, EnvStatus::ReadOnly, "{e:#?}");
        assert!(!e.status.is_cleanable_by_default());
        assert!(
            plan_from_envs(&[e], CleanMode::Quarantine, false, &cfg)
                .items
                .is_empty()
        );
    }
}

#[test]
fn changed_or_protected_output_is_rejected_after_preview() {
    let home = TempDir::new().unwrap();
    let root = home.path();
    let mut cfg = config(root);
    populate(root, "app/Makefile", "all:");
    populate(root, "app/build/one.o", "object");
    let output = root.join("app/build");
    let rows = scan(&cfg, vec![]);
    let plan = plan_from_envs(&[&rows[0]], CleanMode::Quarantine, false, &cfg);
    assert_eq!(plan.items.len(), 1);
    assert!(cfg.toggle_protected_env(&output));
    assert!(
        scan(&cfg, vec![])
            .iter()
            .all(|e| !e.status.is_cleanable_by_default())
    );
    assert!(!cfg.toggle_protected_env(&output));
    populate(&output, "source.cpp", "source");
    let result = execute_plan_with_audit(&plan, AuditAction::ManualClean, &cfg, 0, false);
    assert_eq!((result.succeeded, result.skipped_runtime), (0, 1));
    assert!(output.join("source.cpp").exists());
}

#[test]
#[cfg(unix)]
fn linked_outputs_and_nested_symlinks_are_excluded() {
    use std::os::unix::fs::symlink;
    let home = TempDir::new().unwrap();
    let root = home.path();
    populate(root, "app/Makefile", "all:");
    populate(root, "app/build/app.o", "object");
    populate(root, "keep/notes", "keep");
    symlink(root.join("app/build"), root.join("app/obj")).unwrap();
    symlink(root.join("keep"), root.join("app/build/from_elsewhere")).unwrap();
    let items = scan(&config(root), vec![]);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].status, EnvStatus::ReadOnly);
}

#[test]
fn batch_quarantine_revalidates_generated_data_and_restores_each_output_independently() {
    use devreaper::cleaner::quarantine::QuarantineStore;
    use serde_json::{Value, json};
    use std::io::Write;
    use std::process::{Command, Stdio};
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    populate(
        home,
        ".config/devreaper/config.toml",
        "[scan]\nproject_roots=[\"~/Project\"]\nscan_home_wide=false\n",
    );
    let project = home.join("Project");
    populate(&project, "example/Makefile", "all:");
    populate(&project, "example/build/main.o", "binary");
    populate(&project, "py/small.py", "print(1)");
    populate(&project, "py/__pycache__/small.cpython-311.pyc", "compiled");
    populate(
        &project,
        "app/package.json",
        r#"{"devDependencies":{"vite":"5"}}"#,
    );
    populate(&project, "app/dist/index.html", "never move");
    let first = project.join("example/build");
    let second = project.join("py/__pycache__");
    let third = project.join("app/dist");
    let call = |request: Value| -> Value {
        let mut child = Command::new(env!("CARGO_BIN_EXE_devreaper"))
            .env("HOME", home)
            .env("USERPROFILE", home)
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(child.stdin.take().unwrap(),"{}",json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"quarantine_env","arguments":request}})).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        let response: Value = serde_json::from_slice(&out.stdout).unwrap();
        response["result"].clone()
    };
    let dry = call(json!({"paths":[first,second,third]}));
    assert_eq!(dry["structuredContent"]["item_count"], 2, "{dry}");
    assert_eq!(
        call(json!({"paths":[first,first],"apply":true}))["isError"],
        true
    );
    assert_eq!(call(json!({"path":third,"apply":true}))["isError"], true);
    assert!(first.is_dir() && second.is_dir());
    let result = call(json!({"paths":[first,second,third],"apply":true}));
    assert_eq!(
        result["structuredContent"]["moved"],
        json!([first, second]),
        "{result}"
    );
    assert_eq!(result["structuredContent"]["skipped"], 1);
    assert!(!first.exists() && !second.exists() && third.join("index.html").is_file());
    let vault = QuarantineStore::new(home.join(".local/share/devreaper/quarantine"));
    let items = vault.list_items();
    assert_eq!(items.len(), 2);
    for item in items {
        vault.restore_item(&item.id, false).unwrap();
    }
    assert_eq!(fs::read_to_string(first.join("main.o")).unwrap(), "binary");
    assert_eq!(
        fs::read_to_string(second.join("small.cpython-311.pyc")).unwrap(),
        "compiled"
    );
}

#[test]
fn xcode_derived_data_distinguishes_regenerable_module_data_from_checkout_sources() {
    let home = TempDir::new().unwrap();
    populate(
        home.path(),
        ".config/devreaper/config.toml",
        "[scan]\nproject_roots=[]\nscan_home_wide=false\n",
    );
    let data = home.path().join("Library/Developer/Xcode/DerivedData");
    populate(&data, "ModuleCache.noindex/123/Foo.pcm", "cache");
    populate(&data, "App-abcd/info.plist", "project");
    populate(
        &data,
        "App-abcd/Build/Intermediates.noindex/Debug/Foo.o",
        "generated",
    );
    populate(
        &data,
        "App-abcd/SourcePackages/checkouts/Library/code.swift",
        "source",
    );
    populate(&data, "App-abcd/Build/Products/App.app/App", "release");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_devreaper"))
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .args(["scan", "--envs", "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: devreaper::domain::ScanReport = serde_json::from_slice(&out.stdout).unwrap();
    let rows = report
        .envs
        .iter()
        .filter(|e| e.kind.short_label() == "xcode")
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 4, "{rows:?}");
    assert_eq!(
        rows.iter()
            .filter(|e| e.status == EnvStatus::ReadOnly)
            .count(),
        2
    );
    assert!(
        rows.iter()
            .filter(|e| e.status.is_cleanable_by_default())
            .all(|e| e.path.ends_with("ModuleCache.noindex")
                || e.path.ends_with("Intermediates.noindex"))
    );
}

#[test]
fn vite_cache_is_independently_removable_but_never_counted_or_moved_twice() {
    use devreaper::domain::ScanReport;
    let home = TempDir::new().unwrap();
    let root = home.path();
    let mut cfg = config(root);
    let project = root.join("app");
    let node = project.join("node_modules");
    let vite = node.join(".vite");
    populate(
        &project,
        "package.json",
        r#"{"devDependencies":{"vite":"1"}}"#,
    );
    populate(&node, "pkg/index.js", "dependency");
    populate(&vite, "deps/_metadata.json", "{}");
    populate(&vite, "deps/chunk.js", "generated");
    populate(&vite, "vitest/foo/results.json", "{}");
    let report = ScanReport {
        generated_at: Utc::now(),
        duration_ms: 0,
        disks: vec![],
        runtimes: vec![],
        envs: scan(&cfg, vec![]),
        caches: vec![],
        tmp_groups: vec![],
        tmp_protected_count: 0,
        tmp_last_24h_bytes: 0,
    };
    assert_eq!(report.envs.len(), 2);
    let parent = report.envs.iter().find(|e| e.path == node).unwrap();
    let child = report.envs.iter().find(|e| e.path == vite).unwrap();
    assert_eq!(parent.status, EnvStatus::Active);
    assert_eq!(child.status, EnvStatus::Rebuildable);
    assert_eq!(report.total_env_bytes(), parent.size_bytes);
    assert_eq!(report.env_bytes_on_dev(parent.dev_id), parent.size_bytes);
    assert_eq!(report.reclaimable_env_bytes(), child.size_bytes);
    let plan = plan_from_envs(&[child, parent], CleanMode::Quarantine, false, &cfg);
    assert_eq!(plan.items.len(), 1);
    assert_eq!(plan.items[0].path, node);
    assert!(
        scan(&cfg, vec![proc_in("node", &project)])
            .iter()
            .all(EnvEntry::is_locked)
    );
    cfg.scan
        .protected_env_paths
        .push(vite.display().to_string());
    assert!(
        plan_from_envs(&[child, parent], CleanMode::Quarantine, false, &cfg)
            .items
            .is_empty()
    );
    cfg.scan.protected_env_paths.clear();
    populate(&vite, "local-source.ts", "manual");
    assert!(scan(&cfg, vec![]).iter().all(EnvEntry::is_locked));
    assert!(
        plan_from_envs(&[parent], CleanMode::Quarantine, false, &cfg)
            .items
            .is_empty()
    );
}

#[test]
fn nested_outputs_in_a_volume_vault_are_never_cleanup_targets() {
    use devreaper::cleaner::validate_safe_target;
    use devreaper::scanner::env_detector::discover_env_candidates;

    let home = tempfile::tempdir().unwrap();
    let vault = home.path().join(".devreaper-quarantine/old");
    let target = fixture(&vault, "nested", "Cargo.toml", "target");
    let deps = fixture(&vault, "app", "package.json", "node_modules");
    let visible = fixture(home.path(), "live", "Cargo.toml", "target");
    for root in [home.path(), vault.as_path()] {
        let cfg = config(root);
        let paths: Vec<_> = discover_env_candidates(&cfg).into_iter().map(|e| e.2).collect();
        assert_eq!(paths.contains(&visible), root == home.path());
        for path in [&target, &deps] {
            assert!(!paths.contains(path));
            assert!(validate_safe_target(path, &cfg).is_err());
        }
    }
}
